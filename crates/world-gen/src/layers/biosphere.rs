//! L4 — biosphere: biomes, species, food webs, sapient species.
//!
//! # What this layer decides
//!
//! L4 turns the L3 climate zones into a species roster for the primary planet:
//! how many species the world hosts, *which* authored templates
//! ([`SpeciesTemplate`]) fill that budget, and which of them are sapient.
//! Everything it reads is authored data — `templates/species.json`,
//! `rules/biosphere.json`, the archetype preset in `templates/world.json` and
//! `rules/naming.json` — plus the L3 zone list. Meta-physics and geology are
//! accepted for signature stability only: in this version no L0/L2 quantity
//! changes a selection, because the only per-species tolerances the content pack
//! authors are habitat and trophic, not temperature or crust chemistry.
//!
//! # Interface contract (do not rename)
//!
//! - [`Biosphere::has_life`] — the **source of truth** for
//!   [`crate::layers::celestial::Planet::life_exists`]. The pipeline calls it after
//!   L4 and writes the answer back into L1; L1 must never guess. The old code did
//!   exactly this (`VirtualWorldEngine.ts:288-293`:
//!   `lifeExists = species.length > 0 || sapientSpecies.length > 0`), because
//!   having the celestial layer decide made `lifeExists` disagree with the species
//!   table whenever L4 changed.
//! - [`Biosphere::first_sapient`] — the L4→L5 feedback looks at its `fire_use` and
//!   `manipulators`.
//! - [`Biosphere::species_count`] — the number of **non-sapient** species selected.
//!   The world-wide distinct species total is
//!   `species_count + sapient_species.len()` and never exceeds
//!   [`ResolvedRecipe::species_cap`]; see [`build`].
//!
//! New fields may be added freely (append them at the end, keep the derives).
//!
//! # Determinism
//!
//! Exactly two streams, both on the primary planet's entity:
//!
//! | stream | purpose | consumed by |
//! |--------|---------|-------------|
//! | `Planet#(i+1)` | [`Purpose::Species`] | every selection draw |
//! | `Planet#(i+1)` | [`Purpose::Biome`] | one sapient name each |
//!
//! `Purpose::Biome` is used for names so that a change to `rules/naming.json`
//! (a different syllable inventory, a different pattern weight) moves names and
//! nothing else: species selection never shares a stream with the resolver. This
//! matches the allocation table in [`crate::layers`], which gives L4 exactly
//! `Species` and `Biome`.
//!
//! Draw order inside the `Species` stream, fixed:
//!
//! 1. one `below(max_sapient_species)` for the requested sapient count — **only**
//!    when [`ResolvedRecipe::allow_sapient`] is true, the archetype preset says
//!    [`CountMode::Random`], and `max_sapient_species > 0`;
//! 2. one weighted draw per sapient pick;
//! 3. per climate zone, in [`Climate::zones`] order: one `below(max - min + 1)`
//!    for the zone's target count, then one weighted draw per species actually
//!    **placed**. A candidate that cannot be placed (see "Food web") is never
//!    drawn, so a zone costs `1 + placed` draws, not `1 + target`.
//!
//! Step 3's target draw happens even when the zone can fill nothing, so stream
//! position never depends on eligibility alone. There is no wall clock, no
//! `HashMap` iteration (the two maps involved are `BTreeMap`s from the content
//! pack), and **no floating point**: every quantity this module reads (weights,
//! basis points, gram masses) and every intermediate it computes is integral, so
//! there is no fractional value to quantise and this file contains no `f32`,
//! `f64`, [`crate::types::Fixed`] or libm call.
//!
//! # Selection formula
//!
//! A template `t` is **eligible** for climate index `z` iff at least one of its
//! `habitat_tags` has `habitat_climate_compat[habitat][z] > 0`; an ineligible
//! template is never selected. For an eligible template let
//!
//! ```text
//! best  = max over t.habitat_tags of habitat_climate_compat[h][z]   (1..=3)
//! h*    = the first habitat in t.habitat_tags reaching that maximum
//! spread = |{ h' : habitat_feeding_compat[h*][h'] == 1 }|            (0..=4)
//! delta = habitat_trophic_delta_bp[t.trophic_level][h*]              (bp, 0 if absent)
//! share = trophic_biomass_share_bp[t.trophic_level]                  (bp, 1000 if absent)
//!
//! compat_bp  = 1000 + 500 * (best - 1)                 -> 1000 / 1500 / 2000
//! trophic_bp = max(10000 + delta, 100)                 -> 100x the habitat's trophic fit
//! feeding_bp = 1000 + 250 * spread                     -> 1250 .. 2000
//! weight     = floor(t.weight * compat_bp * trophic_bp * share * feeding_bp / 10^10)
//! ```
//!
//! and `t` enters that zone's weighted draw with `weight`, provided
//! `t.weight > 0`. A template whose authored `weight` is `<= 0` is never drawn;
//! the shipped pack only has positive weights, so this is a guard, not a rule in
//! force. Why each factor is there:
//!
//! - `compat_bp` rewards a habitat/climate pair that the rules call a better fit
//!   (the file uses 0..3: 0 = impossible, 3 = ideal);
//! - `trophic_bp` uses the authored per-habitat trophic adjustment: an apex
//!   predator is easier to sustain above ground (`apex.aerial = +800`) and a
//!   decomposer easy in soil but not in the canopy (`decomposer.aerial = -2000`);
//! - `share` uses the authored biomass pyramid: 4000 bp of the biomass is
//!   producer, 500 bp apex, so a producer template is intrinsically likelier than
//!   an apex one, all else equal;
//! - `feeding_bp` rewards wide feeding reach — a species that can feed in its own
//!   habitat plus three neighbours persists more easily than one that can feed
//!   nowhere but where it lives.
//!
//! The divisor `10^10` keeps the result in the low thousands for real weights
//! (the shipped pack spans roughly 500..270000) while guaranteeing that any
//! template with `weight >= 1` and all-positive factors keeps a positive integer
//! weight, so a documented formula never silently drops a candidate. The
//! intermediate product is computed in `i128`, so no pack of `i32` weights and
//! basis points can overflow it.
//!
//! # Food web (legal by construction)
//!
//! A zone's roster has to be a web that can actually eat, not a bag of templates
//! that happen to share a climate. `rules/biosphere.json` already authors both
//! halves of the relation: the prey each trophic level *supplies*, and the prey
//! each diet *accepts*:
//!
//! ```text
//! supplied prey   producer -> producer, primary_consumer -> herbivore,
//!                 secondary_consumer -> carnivore, apex -> carnivore,
//!                 decomposer -> detritus
//! accepted prey   diet_prey_matrix[template.diet][supplied code] == 1
//! ```
//!
//! The prey column is looked up **by code**, never by position, so a pack that
//! lists `prey_codes` in another order is still read correctly; `validate_rules`
//! keeps requiring that every code is present. A candidate may therefore be
//! placed in a zone only when the zone already holds something it can eat, which
//! L4 guarantees by filling each zone incrementally in trophic order:
//!
//! 1. pick the first trophic stage at or after the cursor that still has a
//!    placeable candidate — producers, then primary consumers, then secondary
//!    consumers / apex / decomposers, wrapping back to producers on the next pick;
//! 2. draw one candidate from that stage's pool, weighted as in "Selection
//!    formula" above;
//! 3. record the prey code it supplies and advance the cursor one stage.
//!
//! The wrap is what makes a zone *ecologically* filled rather than merely legal:
//! a target of three yields a producer, a grazer and a predator (an actual
//! chain), not three producers — without it the first zone would consume the
//! whole catalog's producers and every later zone would be barren.
//!
//! [`TrophicCode::Producer`] is exempt from the prey requirement: a producer
//! fixes its own carbon, so it is placeable in any zone whose habitat/climate
//! compatibility is positive, including an empty one. Every other trophic level
//! needs a matching prey code **in that same zone**, so a zone whose only
//! eligible templates are predators receives zero species: L4 refuses to invent a
//! predator without prey instead of authoring an illegal web.
//!
//! This is a per-zone rule. Sapient species are drawn globally, before any zone,
//! and are not members of a zone's web (see "Sapient species").
//!
//! One consequence worth naming: a zone can now fall short of its target for a
//! *food-web* reason and not only because it ran out of templates. That is the
//! same documented degradation below — `ZoneRoster::target` keeps the request,
//! `species` keeps reality — and still not an error.
//!
//! # Degradation (explicit, never silent)
//!
//! - A zone whose eligible set is smaller than its target takes **all** eligible
//!   templates and stops: `ZoneRoster::target` records what the rules asked for,
//!   `ZoneRoster::species` records what the world actually has.
//! - A zone with **no** eligible template contributes **zero** species. That is a
//!   legitimate outcome (an airless or sterile world), not an error. If every
//!   zone yields zero and there is no sapient species, [`Biosphere::has_life`] is
//!   `false` — also legitimate. L4 only returns an error when the *data* is
//!   inconsistent (see `validate_rules`).
//! - Templates are deduplicated **globally**: one template id appears at most once
//!   in the world, so later zones see a smaller eligible set. Zones are walked in
//!   [`Climate::zones`] order, so the first zone claiming a template keeps it.
//! - [`ResolvedRecipe::species_cap`] is a hard cap on the distinct species total.
//!   Sapients are drawn first, so they reserve their budget; each zone then takes
//!   `min(target, remaining cap)`.
//!
//! The shipped `habitat_climate_compat` has a positive value in every climate
//! column (only `subterranean x oceanic` is 0), so with the shipped pack no
//! template is ever wholly ineligible — the zero-species path is reachable only
//! through an authored pack that really is sterile, or through a habitat whose
//! row is zero for the world's climates. The module docs say this because a
//! reader would otherwise expect an ice world to have no life at all.
//!
//! # Sapient species
//!
//! Candidates are templates with `can_be_sapient == true`, a diet in
//! `sapience_rules.allowed_diets`, a trophic level in
//! `sapience_rules.allowed_trophic`, and
//! `size_grams.min >= sapience_rules.min_body_mass_g`. The comparison uses
//! `size_grams.min` deliberately: a species qualifies when even its **lightest**
//! adult clears the threshold, which is the conservative reading of "minimum body
//! mass for a sapient species" and does not reward a template that is only big at
//! the top of its range.
//!
//! `sapience_rules.min_intelligence_bp` cannot be evaluated here:
//! [`SpeciesTemplate`] has no intelligence field, so `can_be_sapient` is the
//! authored proxy for "clever enough". This is a content-model gap, reported
//! rather than papered over.
//!
//! The requested count is [`ResolvedRecipe::sapient_species_count`] when the
//! archetype preset's `sapient_species_count_mode` is [`CountMode::Fixed`], and a
//! uniform draw in `1..=max_sapient_species` when it is [`CountMode::Random`]. The
//! final count is `min(requested, max_sapient_species, candidates, species_cap)`,
//! picked weighted (by authored template weight) without replacement. Sapients are
//! picked before any zone, so a template can never be both a sapient species and a
//! background species, and sapients cannot be crowded out by zone picks.
//!
//! Derived traits — never invented:
//!
//! - `manipulators` is true iff the template has a [`BodyPlanCode::Bilateral`] or
//!   [`BodyPlanCode::Radial`] body plan. Those two plans give a consistent set of
//!   paired or serial appendages; [`BodyPlanCode::Amorphous`],
//!   [`BodyPlanCode::Asymmetric`] and [`BodyPlanCode::Colonial`] give no reliable
//!   limb to manipulate with.
//! - `fire_use` is `manipulators && biochemistries contains
//!   [`BiochemistryCode::CarbonWater`]`. Fire needs manipulators to tend it and
//!   water-based chemistry to have anything worth burning; a silicon-ammonia or
//!   exotic-chemistry sapient has no authored reason to use combustion.
//!
//! # Validated, not used
//!
//! `rules/biosphere.json` also carries `diet_codes` and `trophic_codes` (used only
//! as the stage order and as the prey-code mapping above), and
//! `producer_grounded_rule`. The last one is accepted but not applied in this
//! version: it describes how a producer's energy budget shifts between habitats,
//! which the selection formula already approximates through `compat_bp` and
//! `feeding_bp`; applying it as well would double-count habitat fit. Every one of
//! these tables is still shape-validated, so a pack whose tables disagree with its
//! own code lists fails loudly here instead of producing a silently skewed
//! roster. `diet_prey_matrix`, `prey_codes` and `habitat_feeding_compat` are read
//! for real — by the food web above and by `feeding_bp` respectively.
//!
//! # Content caveats found while implementing (not fixed here)
//!
//! 1. `habitat_climate_compat` has a positive entry in every climate column
//!    (only `subterranean x oceanic` is 0), so a zone with *no eligible template*
//!    cannot be reached with the shipped pack; that path needs an authored sterile
//!    pack.
//! 2. The catalog holds seven producers and eight consumer/decomposer templates,
//!    and producers are globally deduplicated, so the planet's entire primary
//!    production is spent in the first few zones that claim it. Later zones can be
//!    barren for want of a producer even though their climate is hospitable —
//!    content pressure, not a missing rule.
//! 3. `species_count_by_climate` draws small targets (3..=6 for the wettest
//!    zone); their sum across the fifteen zones is 52, so the default
//!    [`crate::config::DEFAULT_SPECIES_CAP`] of 64 leaves headroom and the cap only
//!    binds for recipes that deliberately ask for a poorer biosphere.
//! 4. Three shipped templates have `can_be_sapient == true`
//!    (`sapient_precursor`, `abyssal_hunter`, `apex_beast`), so `high_fantasy`'s
//!    request for two sapients is reachable; `max_sapient_species = 8` still is
//!    not.

use serde::{Deserialize, Serialize};
use world_content::{
    BiochemistryCode, BiosphereRules, BodyPlanCode, ChannelId, ClimateCode, CountMode, DietCode,
    HabitatCode, PreyCode, SapienceRules, SpeciesTemplate, TrophicCode,
};
use world_rng::{Purpose, RngStream};

use crate::config::ResolvedRecipe;
use crate::content::ResolvedContent;
use crate::error::GenError;
use crate::layers::celestial::CelestialSystem;
use crate::layers::climate::{Climate, ClimateKind};
use crate::layers::geology::Geology;
use crate::layers::meta::MetaPhysics;
use crate::layers::{Draws, layer_key, planet_entity};
use crate::naming::{NameResolver, NamingError};
use crate::types::Layer;

/// The rules document this layer's tables come from.
const RULES_PATH: &str = "rules/biosphere.json";

/// The species catalog, for the "selected id must exist" guard.
const SPECIES_PATH: &str = "templates/species.json";

/// The naming rules, for error attribution when a name cannot be drawn.
const NAMING_PATH: &str = "rules/naming.json";

/// Canonical climate order, identical to [`ClimateKind::ALL`] and to
/// `rules/biosphere.json`'s `climate_codes`.
///
/// Every per-climate table in the pack is indexed by this order; a pack that
/// lists the codes in any other order is rejected by [`validate_rules`] rather
/// than read with the wrong column.
const CLIMATE_ORDER: [ClimateCode; 15] = [
    ClimateCode::TropicalRainforest,
    ClimateCode::TropicalMonsoon,
    ClimateCode::TropicalSavanna,
    ClimateCode::DesertHot,
    ClimateCode::DesertCold,
    ClimateCode::Steppe,
    ClimateCode::Mediterranean,
    ClimateCode::HumidSubtropical,
    ClimateCode::Oceanic,
    ClimateCode::ContinentalHumid,
    ClimateCode::ContinentalDry,
    ClimateCode::Subarctic,
    ClimateCode::Tundra,
    ClimateCode::IceCap,
    ClimateCode::Highland,
];

/// Canonical habitat order: the row order of `habitat_climate_compat` and
/// `habitat_feeding_compat`, and `habitat_codes` in the pack.
const HABITAT_ORDER: [HabitatCode; 4] = [
    HabitatCode::Aquatic,
    HabitatCode::Aerial,
    HabitatCode::Terrestrial,
    HabitatCode::Subterranean,
];

/// Divisor that turns the four basis-point factors into a draw weight.
///
/// See the module-level "Selection formula": the factors are three bp values and
/// one count-derived bp value, so `bp^4 / 10^10` keeps the result in the low
/// thousands and strictly positive for any template with `weight >= 1`.
const WEIGHT_DIVISOR: i128 = 10_000_000_000;

/// Basis points in one whole, used only inside the weight formula.
const BP_SCALE: i64 = 10_000;

/// L4 output: the primary planet's biosphere.
///
/// Field order is the encoding order: append, never reorder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Biosphere {
    /// Number of non-sapient species, summed over every zone.
    ///
    /// The world-wide distinct species total is
    /// `species_count + sapient_species.len()`; it never exceeds
    /// [`ResolvedRecipe::species_cap`]. It equals the sum of
    /// [`Self::zones`]' lengths by construction — [`Self::zones`] is where the
    /// species themselves live.
    pub species_count: u32,
    /// Sapient species, in discovery order. Empty when
    /// [`crate::config::ResolvedRecipe::allow_sapient`] is false.
    pub sapient_species: Vec<SapientTraits>,
    /// Per-zone species composition, one entry per [`Climate::zones`] entry and in
    /// that same order.
    ///
    /// This is the species table the count above only totals: CAP-013 and the
    /// world preview need to know *which* species live *where*, and the food-web
    /// rule is per zone. `species_count == sum(zones[*].species.len())` holds by
    /// construction. A sapient species is not a member of any zone — sapients are
    /// drawn globally, before the zones are filled (see [`build`]).
    pub zones: Vec<ZoneRoster>,
}

impl Biosphere {
    /// Whether life exists at all — **the** source of truth for L1's
    /// `life_exists`.
    #[must_use]
    pub fn has_life(&self) -> bool {
        self.species_count > 0 || !self.sapient_species.is_empty()
    }

    /// The first sapient species, if any (the one L5 builds its civilisation on).
    #[must_use]
    pub fn first_sapient(&self) -> Option<&SapientTraits> {
        self.sapient_species.first()
    }
}

/// The traits of one sapient species that the layers above consume.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SapientTraits {
    /// Display name, in the world's language.
    pub common_name: String,
    /// Whether the species controls fire.
    pub fire_use: bool,
    /// Whether the species has manipulators capable of tool use.
    pub manipulators: bool,
}

/// One climate zone's species selection.
///
/// Part of the frozen output ([`Biosphere::zones`]) and of [`plan_roster`]'s
/// return value, so the per-zone selection rules can be asserted directly instead
/// of inferred from a world-wide count.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneRoster {
    /// The zone's climate kind. Its index into the per-climate tables is the
    /// position of the kind in [`ClimateKind::ALL`], which is the same order as
    /// `rules/biosphere.json`'s `climate_codes` (validated on every build).
    pub kind: ClimateKind,
    /// The species count the rules asked for, before eligibility and the global
    /// cap were applied.
    pub target: u32,
    /// Template ids selected for this zone, in draw order.
    pub species: Vec<String>,
    /// The trophic role of each entry in [`Self::species`], in the same order.
    ///
    /// A parallel vector rather than a struct field on purpose: `species` is the frozen shape the
    /// preview and the tests already read, and the pair is built from one `chosen` list, so the two
    /// cannot disagree. The role used to be dropped here entirely — every world reached the
    /// simulation with `trophic_code: 0` on every species (JOB-0080) — even though the food-web rule
    /// is built from exactly this role.
    ///
    /// Appended after `species`: field order is the encoding order.
    pub roles: Vec<TrophicCode>,
}

/// The selected species roster of one world, before names are rendered.
///
/// Produced by [`plan_roster`] and consumed by [`build`]; exposed so tests (and a
/// UI preview) can see the per-zone composition that [`Biosphere`] only counts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Roster {
    /// Template ids of the sapient species, in selection order.
    pub sapients: Vec<String>,
    /// Per-zone selections, in [`Climate::zones`] order.
    pub zones: Vec<ZoneRoster>,
}

impl Roster {
    /// Total number of non-sapient species selected across every zone.
    #[must_use]
    pub fn species_count(&self) -> u32 {
        self.zones
            .iter()
            .map(|zone| zone.species.len())
            .sum::<usize>()
            .try_into()
            .unwrap_or(u32::MAX)
    }
}

/// Builds L4.
///
/// Selection is decided by [`plan_roster`]; this function adds the two things the
/// frozen output needs beyond template ids: names for the sapient species (drawn
/// from the `Purpose::Biome` stream, one name each, in roster order) and the
/// derived `fire_use` / `manipulators` traits. Non-sapient species keep their
/// template ids (they are listed in [`Biosphere::zones`]) but are not named:
/// nothing above L4 consumes a background species' name, and a name per species
/// would spend the resolver on output no consumer reads.
///
/// `meta` and `geology` are accepted for signature stability; no L0/L2 value
/// enters a selection in this version.
///
/// # Errors
///
/// [`GenError::Content`] when `rules/biosphere.json` or `templates/species.json`
/// disagrees with itself or with the compiled-in `CLIMATE_ORDER` /
/// `HABITAT_ORDER`, or when a selected template id is missing from the catalog;
/// [`GenError::Invariant`] when L1 produced no primary planet;
/// [`GenError::Rng`] when a draw stream is exhausted.
pub fn build(
    recipe: &ResolvedRecipe,
    _meta: &MetaPhysics,
    celestial: &CelestialSystem,
    _geology: &Geology,
    climate: &Climate,
    content: &ResolvedContent<'_>,
) -> Result<Biosphere, GenError> {
    let roster = plan_roster(recipe, celestial, climate, content)?;
    let mut sapient_species = Vec::with_capacity(roster.sapients.len());

    // Lazy: a world with no sapients needs no name at all, so a broken naming
    // document must not fail a world that will never read it.
    if !roster.sapients.is_empty() {
        let resolver = NameResolver::new(content).map_err(naming_error)?;
        let entity = planet_entity(usize::from(celestial.primary_planet_index));
        let mut names = RngStream::new(layer_key(
            recipe.layer_seeds.planet.get(),
            entity,
            Purpose::Biome,
            0,
        ));
        for id in &roster.sapients {
            let template = template_by_id(content, id)?;
            let common_name = resolver
                .generate(ChannelId::SpeciesName, &mut names)
                .map_err(naming_error)?;
            sapient_species.push(SapientTraits {
                common_name,
                fire_use: uses_fire(template),
                manipulators: has_manipulators(template),
            });
        }
    }

    Ok(Biosphere {
        species_count: roster.species_count(),
        sapient_species,
        zones: roster.zones,
    })
}

/// Plans the world's species roster without rendering any name.
///
/// This is the whole of L4's decision logic: validate the pack, draw the sapient
/// count and the sapient species, then walk the climate zones in order and fill
/// each one from its eligible, not-yet-used templates. [`build`] wraps it.
///
/// # Errors
///
/// The same data and RNG errors as [`build`], minus the naming ones.
pub fn plan_roster(
    recipe: &ResolvedRecipe,
    celestial: &CelestialSystem,
    climate: &Climate,
    content: &ResolvedContent<'_>,
) -> Result<Roster, GenError> {
    validate_rules(content.biosphere)?;

    if celestial.primary_planet().is_none() {
        return Err(GenError::Invariant {
            layer: Layer::Biosphere,
            rule: "L1 always produces a primary planet",
        });
    }

    let rules = content.biosphere;
    let species = content.species;
    let entity = planet_entity(usize::from(celestial.primary_planet_index));
    let mut draws = Draws::open(
        recipe.layer_seeds.planet,
        entity,
        Purpose::Species,
        Layer::Biosphere,
    );

    // One shared map of claimed templates: sapients first, then zone picks, in
    // draw order, so "one id at most once per world" needs no second search.
    let mut used = vec![false; species.len()];

    // --- 1. Sapient species ---------------------------------------------------
    let sapience = &rules.sapience_rules;
    let requested = if recipe.allow_sapient {
        match content.archetype.preset.sapient_species_count_mode {
            CountMode::Fixed => u32::from(recipe.sapient_species_count),
            CountMode::Random => {
                let ceiling = u32::from(sapience.max_sapient_species);
                if ceiling == 0 {
                    0
                } else {
                    // Uniform in `1..=ceiling`, as documented.
                    1 + draws.below(ceiling)?
                }
            }
        }
    } else {
        0
    };

    let candidates = sapient_candidates(species, sapience);
    let limit = requested
        .min(u32::from(sapience.max_sapient_species))
        .min(u32::try_from(candidates.len()).unwrap_or(u32::MAX))
        .min(u32::from(recipe.species_cap));

    let mut sapients: Vec<usize> = Vec::new();
    while u32::try_from(sapients.len()).unwrap_or(u32::MAX) < limit {
        let pool: Vec<Candidate> = candidates
            .iter()
            .copied()
            .filter(|index| !used[*index])
            .filter_map(|index| {
                let weight = u64::try_from(species[index].weight).unwrap_or(0);
                (weight > 0).then_some(Candidate {
                    template_index: index,
                    weight,
                })
            })
            .collect();
        let Some(index) = weighted_pick(&mut draws, &pool)? else {
            break;
        };
        used[index] = true;
        sapients.push(index);
    }

    // --- 2. Per-zone species --------------------------------------------------
    let mut remaining_cap = u32::from(recipe.species_cap)
        .saturating_sub(u32::try_from(sapients.len()).unwrap_or(u32::MAX));
    let mut zones = Vec::with_capacity(climate.zones.len());
    for zone in &climate.zones {
        let zone_index = climate_index(zone.kind);
        let range = rules
            .species_count_by_climate
            .get(zone_index)
            .copied()
            .ok_or_else(|| {
                content_error(format!(
                    "`species_count_by_climate` has no entry {zone_index} for climate `{kind}`",
                    kind = zone.kind.as_str()
                ))
            })?;

        // One draw per zone, always: the target does not depend on eligibility.
        let span = range.max - range.min + 1;
        let target = range.min + draws.below(span)?;
        let take = target.min(remaining_cap);

        // Fill the zone in trophic order, each pick drawn only once the zone holds
        // something that pick can eat (module docs, "Food web"). `prey` is the prey
        // codes already present in *this* zone; `cursor` is the stage to try first.
        let mut prey: Vec<PreyCode> = Vec::new();
        let mut chosen: Vec<usize> = Vec::new();
        let mut cursor = 0_usize;
        while u32::try_from(chosen.len()).unwrap_or(u32::MAX) < take {
            let Some((index, stage)) =
                place_next(species, rules, zone_index, &used, &prey, cursor, &mut draws)?
            else {
                // No placeable template left at any stage: fewer candidates than the
                // target asked for, or the web cannot be extended. Documented
                // degradation, not an error.
                break;
            };
            used[index] = true;
            prey.push(supplied_prey(species[index].trophic_level));
            chosen.push(index);
            cursor = (stage + 1) % TROPHIC_STAGES;
        }

        remaining_cap =
            remaining_cap.saturating_sub(u32::try_from(chosen.len()).unwrap_or(u32::MAX));
        zones.push(ZoneRoster {
            kind: zone.kind,
            target,
            species: chosen
                .iter()
                .map(|index| species[*index].id.clone())
                .collect(),
            roles: chosen
                .iter()
                .map(|index| species[*index].trophic_level)
                .collect(),
        });
        // 两个平行向量必须同长：它们由同一个 `chosen` 列表生成，读者按索引取角色。
        debug_assert_eq!(
            zones.last().map_or(0, |zone| zone.species.len()),
            zones.last().map_or(0, |zone| zone.roles.len()),
            "the per-zone species and roles vectors must stay in step"
        );
    }

    Ok(Roster {
        sapients: sapients
            .iter()
            .map(|index| species[*index].id.clone())
            .collect(),
        zones,
    })
}

/// One eligible template and its draw weight.
///
/// `weight` is always `>= 1` for a candidate that reaches [`weighted_pick`].
struct Candidate {
    /// Index into [`ResolvedContent::species`].
    template_index: usize,
    /// Non-normalised integer weight, see the module-level formula.
    weight: u64,
}

/// Index of `kind` in [`CLIMATE_ORDER`] (which equals [`ClimateKind::ALL`]).
///
/// A plain `match` rather than a discriminant cast: the mapping is the layer's
/// own frozen table, and enumeration order is not an ABI promise.
fn climate_index(kind: ClimateKind) -> usize {
    match kind {
        ClimateKind::TropicalRainforest => 0,
        ClimateKind::TropicalMonsoon => 1,
        ClimateKind::TropicalSavanna => 2,
        ClimateKind::DesertHot => 3,
        ClimateKind::DesertCold => 4,
        ClimateKind::Steppe => 5,
        ClimateKind::Mediterranean => 6,
        ClimateKind::HumidSubtropical => 7,
        ClimateKind::Oceanic => 8,
        ClimateKind::ContinentalHumid => 9,
        ClimateKind::ContinentalDry => 10,
        ClimateKind::Subarctic => 11,
        ClimateKind::Tundra => 12,
        ClimateKind::IceCap => 13,
        ClimateKind::Highland => 14,
    }
}

/// Row index of `habitat` in [`HABITAT_ORDER`].
fn habitat_index(habitat: HabitatCode) -> usize {
    match habitat {
        HabitatCode::Aquatic => 0,
        HabitatCode::Aerial => 1,
        HabitatCode::Terrestrial => 2,
        HabitatCode::Subterranean => 3,
    }
}

/// The best habitat/climate fit of `template` for `zone_index`.
///
/// Returns `None` when no habitat tag reaches a positive compatibility, which is
/// exactly the "ineligible for this zone" condition (module rule 4). Ties are
/// broken by the template's own tag order, so the result is deterministic.
fn best_compatibility(
    template: &SpeciesTemplate,
    rules: &BiosphereRules,
    zone_index: usize,
) -> Option<(i8, HabitatCode)> {
    let mut best: Option<(i8, HabitatCode)> = None;
    for habitat in &template.habitat_tags {
        // A malformed row is rejected by `validate_rules`; skipping here keeps a
        // short or missing row from hiding a *different* habitat tag that fits.
        let Some(row) = rules.habitat_climate_compat.get(habitat_index(*habitat)) else {
            continue;
        };
        let Some(&compat) = row.get(zone_index) else {
            continue;
        };
        if best.is_none_or(|(current, _)| compat > current) {
            best = Some((compat, *habitat));
        }
    }
    best.filter(|(compat, _)| *compat > 0)
}

/// How many habitats the species can feed in from `habitat` (including itself).
///
/// `habitat_feeding_compat[from][to] == 1` means a species living in `from` can
/// feed in `to`; the count is the species' feeding reach.
fn feeding_spread(rules: &BiosphereRules, habitat: HabitatCode) -> i64 {
    let Some(row) = rules.habitat_feeding_compat.get(habitat_index(habitat)) else {
        return 0;
    };
    i64::try_from(row.iter().filter(|value| **value == 1).count()).unwrap_or(0)
}

/// The draw weight of one eligible `(template, zone)` pair; see the module docs.
///
/// `0` means "never drawn" and only arises from an authored non-positive
/// [`SpeciesTemplate::weight`].
fn adjusted_weight(
    template: &SpeciesTemplate,
    rules: &BiosphereRules,
    compat: i8,
    habitat: HabitatCode,
) -> u64 {
    if template.weight <= 0 {
        return 0;
    }

    let compat_bp = 1_000 + 500 * (i64::from(compat) - 1);
    let delta_bp = rules
        .habitat_trophic_delta_bp
        .get(&template.trophic_level)
        .and_then(|per_habitat| per_habitat.get(&habitat))
        .copied()
        .unwrap_or(0);
    let trophic_bp = (BP_SCALE + i64::from(delta_bp)).max(100);
    let share_bp = i64::from(
        rules
            .trophic_biomass_share_bp
            .get(&template.trophic_level)
            .copied()
            .unwrap_or(1_000),
    )
    .max(1);
    let feeding_bp = 1_000 + 250 * feeding_spread(rules, habitat);

    let numerator = i128::from(template.weight)
        * i128::from(compat_bp)
        * i128::from(trophic_bp)
        * i128::from(share_bp)
        * i128::from(feeding_bp);
    u64::try_from(numerator / WEIGHT_DIVISOR).unwrap_or(u64::MAX)
}

/// Number of trophic stages a zone is filled through, in placement order.
const TROPHIC_STAGES: usize = 3;

/// The stage a template competes in when a zone is filled: producers, then
/// primary consumers, then everything that eats a consumer (module docs, "Food
/// web").
fn trophic_stage(trophic: TrophicCode) -> usize {
    match trophic {
        TrophicCode::Producer => 0,
        TrophicCode::PrimaryConsumer => 1,
        TrophicCode::SecondaryConsumer | TrophicCode::Apex | TrophicCode::Decomposer => 2,
    }
}

/// The prey code a species of this trophic level supplies to a predator.
///
/// This is the mapping `prey_codes` authors, stated once so the food-web rule has
/// a single definition: an herbivore is what a carnivore eats, detritus is what a
/// decomposer leaves behind. It is public so the food-web assertions in
/// `tests/layers_l4_biosphere.rs` are bound to this definition instead of to a
/// second copy of it.
pub fn supplied_prey(trophic: TrophicCode) -> PreyCode {
    match trophic {
        TrophicCode::Producer => PreyCode::Producer,
        TrophicCode::PrimaryConsumer => PreyCode::Herbivore,
        TrophicCode::SecondaryConsumer | TrophicCode::Apex => PreyCode::Carnivore,
        TrophicCode::Decomposer => PreyCode::Detritus,
    }
}

/// The trophic level a role occupies, as the simulation records it in
/// [`SpeciesRecord`](../../world_sim/state/struct.SpeciesRecord.html).
///
/// Public so `app-api` can carry the generator's role into the world state without depending on
/// `world-content` directly (it already reads `ZoneRoster`), and so the level definition lives in
/// one place instead of being re-matched by every reader.
#[must_use]
pub fn trophic_level(trophic: TrophicCode) -> u8 {
    trophic.level()
}

/// Whether `template` may be placed where `prey` are the prey codes present.
///
/// A producer fixes its own carbon and needs no prey; every other trophic level
/// needs an author-sanctioned prey in the zone, which is what makes the roster a
/// legal food web by construction rather than by luck (module docs, "Food web").
fn can_feed(template: &SpeciesTemplate, rules: &BiosphereRules, prey: &[PreyCode]) -> bool {
    if template.trophic_level == TrophicCode::Producer {
        return true;
    }
    let Some(row) = rules
        .diet_codes
        .iter()
        .position(|code| *code == template.diet)
        .and_then(|row| rules.diet_prey_matrix.get(row))
    else {
        // `validate_rules` rejects a matrix that does not cover the diets; a
        // missing row here can only mean a table that changed after validation.
        return false;
    };
    prey.iter().any(|code| {
        rules
            .prey_codes
            .iter()
            .position(|candidate| candidate == code)
            .and_then(|column| row.get(column))
            .is_some_and(|value| *value == 1)
    })
}

/// The eligible, unclaimed, placeable candidates for one climate zone and stage.
fn stage_candidates(
    species: &[SpeciesTemplate],
    rules: &BiosphereRules,
    zone_index: usize,
    used: &[bool],
    prey: &[PreyCode],
    stage: usize,
) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (index, template) in species.iter().enumerate() {
        if used[index] || trophic_stage(template.trophic_level) != stage {
            continue;
        }
        let Some((compat, habitat)) = best_compatibility(template, rules, zone_index) else {
            continue;
        };
        let weight = adjusted_weight(template, rules, compat, habitat);
        if weight == 0 || !can_feed(template, rules, prey) {
            continue;
        }
        out.push(Candidate {
            template_index: index,
            weight,
        });
    }
    out
}

/// Places one species in a zone: the next stage with a placeable candidate,
/// wrapping from `cursor` and stopping after one full lap.
///
/// Returns the template index together with the stage it was drawn from (the
/// caller advances its cursor past that stage). `None` means the zone cannot be
/// extended any further by *any* stage.
fn place_next(
    species: &[SpeciesTemplate],
    rules: &BiosphereRules,
    zone_index: usize,
    used: &[bool],
    prey: &[PreyCode],
    cursor: usize,
    draws: &mut Draws,
) -> Result<Option<(usize, usize)>, GenError> {
    for offset in 0..TROPHIC_STAGES {
        let stage = (cursor + offset) % TROPHIC_STAGES;
        let pool = stage_candidates(species, rules, zone_index, used, prey, stage);
        if pool.is_empty() {
            continue;
        }
        if let Some(index) = weighted_pick(draws, &pool)? {
            return Ok(Some((index, stage)));
        }
    }
    Ok(None)
}

/// Draws one candidate proportionally to its weight (`None` when nothing is left).
///
/// The draw width is a `u32` because that is what [`Draws::below`] takes; a
/// weight sum above `u32::MAX` is proportionally rescaled into range first. Real
/// packs never come close (the shipped roster sums to ~10^6), so the rescale only
/// protects against a pathological catalog rather than changing any real world.
fn weighted_pick(draws: &mut Draws, candidates: &[Candidate]) -> Result<Option<usize>, GenError> {
    if candidates.is_empty() {
        return Ok(None);
    }
    let total: u128 = candidates.iter().map(|c| u128::from(c.weight)).sum();
    if total == 0 {
        return Ok(None);
    }

    let mut weights: Vec<u64> = candidates.iter().map(|c| c.weight).collect();
    if total > u128::from(u32::MAX) {
        let ceiling = u128::from(u32::MAX);
        for weight in &mut weights {
            let scaled = (u128::from(*weight) * ceiling / total).max(1);
            *weight = u64::try_from(scaled).unwrap_or(u64::MAX);
        }
    }

    let width = weights
        .iter()
        .copied()
        .fold(0_u64, u64::saturating_add)
        .min(u64::from(u32::MAX));
    let width = u32::try_from(width).unwrap_or(u32::MAX).max(1);
    let draw = u64::from(draws.below(width)?);

    let mut cumulative = 0_u64;
    for (position, weight) in weights.iter().enumerate() {
        cumulative = cumulative.saturating_add(*weight);
        if draw < cumulative {
            return Ok(Some(candidates[position].template_index));
        }
    }
    // Only reachable when the width was clamped for a pathological catalog: the
    // heaviest remaining tail absorbs the truncated draw.
    Ok(candidates.last().map(|candidate| candidate.template_index))
}

/// Template indices that may become sapient, in catalog order.
fn sapient_candidates(species: &[SpeciesTemplate], sapience: &SapienceRules) -> Vec<usize> {
    species
        .iter()
        .enumerate()
        .filter(|(_, template)| template.can_be_sapient)
        .filter(|(_, template)| sapience.allowed_diets.contains(&template.diet))
        .filter(|(_, template)| sapience.allowed_trophic.contains(&template.trophic_level))
        .filter(|(_, template)| template.size_grams.min >= sapience.min_body_mass_g)
        .map(|(index, _)| index)
        .collect()
}

/// Whether a template's body plan gives it manipulators (see the module docs).
fn has_manipulators(template: &SpeciesTemplate) -> bool {
    template
        .body_plans
        .iter()
        .any(|plan| matches!(plan, BodyPlanCode::Bilateral | BodyPlanCode::Radial))
}

/// Whether a template has both manipulators and water-based chemistry.
fn uses_fire(template: &SpeciesTemplate) -> bool {
    has_manipulators(template)
        && template
            .biochemistries
            .contains(&BiochemistryCode::CarbonWater)
}

/// Looks up a selected template id in the catalog.
fn template_by_id<'a>(
    content: &'a ResolvedContent<'_>,
    id: &str,
) -> Result<&'a SpeciesTemplate, GenError> {
    content
        .species
        .iter()
        .find(|template| template.id == id)
        .ok_or_else(|| {
            GenError::content(
                SPECIES_PATH,
                format!(
                    "the biosphere selected template `{id}`, which the catalog does not define"
                ),
            )
        })
}

/// Attributes a naming failure to the naming rules document.
///
/// [`NamingError`] has no path accessor, and it already names the offending
/// document, id or channel in its own message, so the layer reports the document
/// this layer read and forwards the reason verbatim.
fn naming_error(source: NamingError) -> GenError {
    GenError::content(NAMING_PATH, source.to_string())
}

/// A `rules/biosphere.json` inconsistency, attributed to that document.
fn content_error(reason: impl Into<String>) -> GenError {
    GenError::content(RULES_PATH, reason)
}

/// The error for a positional mismatch between a pack table and the layer's order.
fn order_error(table: &str, position: usize, found: &str, expected: &str) -> GenError {
    content_error(format!(
        "`{table}[{position}]` is `{found}`, but this generator indexes that table by \
         `{expected}` at position {position}"
    ))
}

/// Validates every table L4 reads, once per build.
///
/// The point is to make a positional disagreement between the pack and the
/// compiled-in orders a loud failure instead of a silently wrong world: index `i`
/// of every per-climate table must mean [`CLIMATE_ORDER`]`[i]`, and every per-
/// habitat row must mean [`HABITAT_ORDER`]`[i]`. Shapes are checked as well
/// (matrix widths, matching code lists, the biomass pyramid summing to 100%).
///
/// # Errors
///
/// [`GenError::Content`] naming the offending table and position.
fn validate_rules(rules: &BiosphereRules) -> Result<(), GenError> {
    // --- code lists -----------------------------------------------------------
    if rules.climate_codes.len() != CLIMATE_ORDER.len() {
        return Err(content_error(format!(
            "`climate_codes` has {} entries, this generator knows {} climates",
            rules.climate_codes.len(),
            CLIMATE_ORDER.len()
        )));
    }
    for (position, code) in rules.climate_codes.iter().enumerate() {
        if *code != CLIMATE_ORDER[position] {
            return Err(order_error(
                "climate_codes",
                position,
                &format!("{code:?}"),
                &format!("{:?}", CLIMATE_ORDER[position]),
            ));
        }
    }

    if rules.habitat_codes.len() != HABITAT_ORDER.len() {
        return Err(content_error(format!(
            "`habitat_codes` has {} entries, this generator knows {} habitats",
            rules.habitat_codes.len(),
            HABITAT_ORDER.len()
        )));
    }
    for (position, code) in rules.habitat_codes.iter().enumerate() {
        if *code != HABITAT_ORDER[position] {
            return Err(order_error(
                "habitat_codes",
                position,
                &format!("{code:?}"),
                &format!("{:?}", HABITAT_ORDER[position]),
            ));
        }
    }

    check_code_list("diet_codes", rules.diet_codes.len(), 3, || {
        rules.diet_codes.contains(&DietCode::Herbivore)
            && rules.diet_codes.contains(&DietCode::Carnivore)
            && rules.diet_codes.contains(&DietCode::Omnivore)
    })?;
    check_code_list("prey_codes", rules.prey_codes.len(), 5, || {
        rules.prey_codes.contains(&PreyCode::Producer)
            && rules.prey_codes.contains(&PreyCode::Herbivore)
            && rules.prey_codes.contains(&PreyCode::Carnivore)
            && rules.prey_codes.contains(&PreyCode::Omnivore)
            && rules.prey_codes.contains(&PreyCode::Detritus)
    })?;
    check_code_list("trophic_codes", rules.trophic_codes.len(), 5, || {
        rules.trophic_codes.contains(&TrophicCode::Producer)
            && rules.trophic_codes.contains(&TrophicCode::PrimaryConsumer)
            && rules
                .trophic_codes
                .contains(&TrophicCode::SecondaryConsumer)
            && rules.trophic_codes.contains(&TrophicCode::Decomposer)
            && rules.trophic_codes.contains(&TrophicCode::Apex)
    })?;

    // --- matrices -------------------------------------------------------------
    check_matrix(
        "habitat_climate_compat",
        &rules.habitat_climate_compat,
        HABITAT_ORDER.len(),
        CLIMATE_ORDER.len(),
    )?;
    check_matrix(
        "habitat_feeding_compat",
        &rules.habitat_feeding_compat,
        HABITAT_ORDER.len(),
        HABITAT_ORDER.len(),
    )?;
    check_matrix(
        "diet_prey_matrix",
        &rules.diet_prey_matrix,
        rules.diet_codes.len(),
        rules.prey_codes.len(),
    )?;

    // --- per-climate species budget ------------------------------------------
    if rules.species_count_by_climate.len() != CLIMATE_ORDER.len() {
        return Err(content_error(format!(
            "`species_count_by_climate` has {} entries, this generator knows {} climates",
            rules.species_count_by_climate.len(),
            CLIMATE_ORDER.len()
        )));
    }
    for (position, range) in rules.species_count_by_climate.iter().enumerate() {
        if range.min > range.max {
            return Err(content_error(format!(
                "`species_count_by_climate[{position}]` has min {} above max {}",
                range.min, range.max
            )));
        }
    }

    // --- biomass pyramid ------------------------------------------------------
    let mut biomass_sum = 0_i64;
    for trophic in [
        TrophicCode::Producer,
        TrophicCode::PrimaryConsumer,
        TrophicCode::SecondaryConsumer,
        TrophicCode::Decomposer,
        TrophicCode::Apex,
    ] {
        let share = rules
            .trophic_biomass_share_bp
            .get(&trophic)
            .copied()
            .ok_or_else(|| {
                content_error(format!(
                    "`trophic_biomass_share_bp` has no entry for `{trophic:?}`"
                ))
            })?;
        if share < 0 {
            return Err(content_error(format!(
                "`trophic_biomass_share_bp.{trophic:?}` is negative ({share})"
            )));
        }
        biomass_sum += i64::from(share);
    }
    if biomass_sum != BP_SCALE {
        return Err(content_error(format!(
            "`trophic_biomass_share_bp` sums to {biomass_sum} bp, not {} bp",
            BP_SCALE
        )));
    }

    Ok(())
}

/// Checks one code list: exact length plus "every known code is present".
fn check_code_list(
    table: &str,
    length: usize,
    expected: usize,
    covers_all: impl FnOnce() -> bool,
) -> Result<(), GenError> {
    if length != expected {
        return Err(content_error(format!(
            "`{table}` has {length} entries, this generator knows {expected}"
        )));
    }
    if !covers_all() {
        return Err(content_error(format!(
            "`{table}` does not list every code this generator knows"
        )));
    }
    Ok(())
}

/// Checks a `rows x columns` matrix of `i8` against the expected shape.
fn check_matrix(
    table: &str,
    matrix: &[Vec<i8>],
    rows: usize,
    columns: usize,
) -> Result<(), GenError> {
    if matrix.len() != rows {
        return Err(content_error(format!(
            "`{table}` has {} rows, expected {rows}",
            matrix.len()
        )));
    }
    for (position, row) in matrix.iter().enumerate() {
        if row.len() != columns {
            return Err(content_error(format!(
                "`{table}[{position}]` has {} columns, expected {columns}",
                row.len()
            )));
        }
    }
    Ok(())
}
