//! Individual animals, as a read model over the species biomass ledger.
//!
//! Individuals are **derived, never authoritative**. A caller asking "what animals are in this
//! region" gets views computed from `Ecology::biomass` and the event log; nothing here writes to
//! the world, so an individual can never contradict — or worse, overwrite — the population total
//! it was derived from. That is the invariant the ecosystem is built on: the biomass ledger is the
//! single source of truth, and every finer-grained view is a projection of it.
//!
//! The views are deterministic: the same world produces the same individual ids, the same masses
//! and the same injuries, because every variation comes from [`super::geography::splitmix64`] over
//! the species counter and the world seed rather than from a clock or a random source.

use world_domain::{EntityId, Grams};

use crate::state::WorldState;

use super::ecology::{biomass_of, is_known_species, species_name, trophic_of};
use super::geography::splitmix64;
use super::predation::{MAX_INJURY_BP, herd_size};
use super::recent_events;

/// The most individuals a card view lists for one species.
pub const MAX_INDIVIDUALS_PER_SPECIES: usize = 256;

/// How many sampled individuals a card view returns per species.
pub const SAMPLE_PER_SPECIES: usize = 8;

/// The biomass one individual stands for, in grams.
pub const INDIVIDUAL_MASS: Grams = Grams::new(10);

/// One observed animal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndividualView {
    /// The derived individual id.
    pub id: EntityId,
    /// The species the individual belongs to.
    pub species: EntityId,
    /// The region the individual lives in.
    pub region: EntityId,
    /// The individual's biomass, in grams.
    pub mass: Grams,
    /// How hungry the individual is, `0..=10_000`.
    pub hunger_bp: i32,
    /// How healthy the individual is, `0..=10_000`.
    pub health_bp: i32,
    /// How injured the individual is, `0..=10_000`.
    ///
    /// This is behaviour-layer state: it never touches a health field owned elsewhere. A predator
    /// reads `health_bp - injury_bp` through [`IndividualView::effective_health_bp`].
    pub injury_bp: i32,
    /// How many animals the individual moves with.
    pub herd_size: u32,
}

impl IndividualView {
    /// The health a predator can actually overcome: health reduced by injury, floored at zero.
    #[must_use]
    pub fn effective_health_bp(self) -> i32 {
        self.health_bp.saturating_sub(self.injury_bp).max(0)
    }
}

/// How many individuals a species' biomass represents, before any sampling cap.
#[must_use]
pub fn population_estimate(state: &WorldState, species: EntityId) -> u32 {
    let biomass = biomass_of(state, species);
    if biomass <= Grams::ZERO {
        return 0;
    }
    let units = biomass.get() / INDIVIDUAL_MASS.get().max(1);
    u32::try_from(units).unwrap_or(u32::MAX)
}

/// The injury a species carries, summed from recent predation events against it.
///
/// Injuries fade: only the most recent hit counts, and it is clamped to [`MAX_INJURY_BP`]. Reading
/// the log rather than a stored field means an injury cannot outlive the events that justify it.
#[must_use]
pub fn injury_bp_of(state: &WorldState, species: EntityId) -> i32 {
    let mut injury = 0i32;
    for event in recent_events(state) {
        let kind = event.kind().as_str();
        let is_hunt = kind == super::EVENT_KIND_PREDATION || kind == super::EVENT_KIND_HERBIVORY;
        if !is_hunt || event.subject() != species {
            continue;
        }
        let Some((_prey, _amount, recorded_injury, _caught)) =
            super::predation::read_predation_payload(event.payload())
        else {
            continue;
        };
        injury = recorded_injury;
    }
    injury.clamp(0, MAX_INJURY_BP)
}

/// The hunger an individual of this species would feel, given how degraded its region is.
///
/// A healthy region leaves animals fed; a degraded one leaves them hungry, which is the visible
/// consequence of environmental decay rather than a separate counter.
#[must_use]
pub fn hunger_bp_of(state: &WorldState, species: EntityId) -> i32 {
    let region = super::ecology::habitat(state, species);
    let Some(region) = region else {
        return 0;
    };
    let environment = super::environment::region_environment(state, region);
    let degradation = i32::from(environment.degradation);
    degradation
        .saturating_mul(super::FULL_SCALE_BP)
        .saturating_div(i32::from(super::environment::DEGRADATION_MAX).max(1))
        .clamp(0, super::FULL_SCALE_BP)
}

/// The health an individual of this species would show, from its population's share of capacity.
///
/// A population far below the region's carrying capacity is in good shape; one pressed against it
/// shows the stress of scarcity.
#[must_use]
pub fn health_bp_of(state: &WorldState, species: EntityId) -> i32 {
    let Some(region) = super::ecology::habitat(state, species) else {
        return super::FULL_SCALE_BP;
    };
    let capacity = super::ecology::base_producer_capacity(state, region);
    let biomass = biomass_of(state, species);
    if capacity <= Grams::ZERO || biomass <= Grams::ZERO {
        return super::FULL_SCALE_BP;
    }
    let fill_bp = biomass
        .get()
        .saturating_mul(i64::from(super::FULL_SCALE_BP))
        .saturating_div(capacity.get().max(1));
    let fill_bp = i32::try_from(fill_bp)
        .unwrap_or(super::FULL_SCALE_BP)
        .clamp(0, super::FULL_SCALE_BP);
    // Full capacity means the population is at its limits: the healthiest value is when fill is
    // moderate, so map fill to a floor of 40% health.
    let floor = 4_000;
    (super::FULL_SCALE_BP - (fill_bp.saturating_div(2))).max(floor)
}

/// The individual ids a species exposes, derived from the world seed and the species counter.
#[must_use]
pub fn individual_ids(state: &WorldState, species: EntityId) -> Vec<EntityId> {
    let population = population_estimate(state, species);
    let count = usize::try_from(population)
        .unwrap_or(usize::MAX)
        .min(MAX_INDIVIDUALS_PER_SPECIES);
    let seed = splitmix64(
        state.meta.world_seed ^ u64::try_from(species.raw() & u128::from(u64::MAX)).unwrap_or(0),
    );
    (0..count)
        .filter_map(|index| {
            let offset = splitmix64(seed ^ u64::try_from(index).unwrap_or(0));
            EntityId::from_parts(
                world_domain::EntityKind::Creature,
                u128::from(offset).saturating_add(1),
            )
            .ok()
        })
        .collect()
}

/// Observes a species, returning up to [`SAMPLE_PER_SPECIES`] individual views.
///
/// This is a pure projection: it reads the world and returns values. Calling it a thousand times
/// leaves the world bit-for-bit identical, which is exactly why an individual view can never
/// overwrite the population it came from.
#[must_use]
pub fn observe(state: &WorldState, species: EntityId) -> Vec<IndividualView> {
    if !is_known_species(state, species) {
        return Vec::new();
    }
    let population = population_estimate(state, species);
    if population == 0 {
        return Vec::new();
    }
    let Some(region) = super::ecology::habitat(state, species) else {
        return Vec::new();
    };
    let herd = herd_size(biomass_of(state, species));
    let hunger = hunger_bp_of(state, species);
    let health = health_bp_of(state, species);
    let injury = injury_bp_of(state, species);
    let ids = individual_ids(state, species);
    let sample = ids.len().min(SAMPLE_PER_SPECIES);
    let total = biomass_of(state, species);
    let mut views = Vec::with_capacity(sample);
    for (index, id) in ids.into_iter().take(sample).enumerate() {
        // Split the biomass evenly, giving the remainder to the first individuals so the masses sum
        // back to the species total.
        let base = total.get() / i64::from(population).max(1);
        let remainder = total.get() % i64::from(population).max(1);
        let extra = i64::try_from(index).unwrap_or(i64::MAX);
        let mass = base.saturating_add(if extra < remainder { 1 } else { 0 });
        views.push(IndividualView {
            id,
            species,
            region,
            mass: Grams::new(mass.max(0)),
            hunger_bp: hunger,
            health_bp: health,
            injury_bp: injury,
            herd_size: herd,
        });
    }
    views
}

/// The trophic role of a species, for a card that wants to say what the animal eats.
#[must_use]
pub fn trophic_label(state: &WorldState, species: EntityId) -> &'static str {
    super::ecology::trophic_name(trophic_of(state, species).unwrap_or(0))
}

/// A one-line summary of a species, as a card header would show it.
#[must_use]
pub fn card_title(state: &WorldState, species: EntityId) -> String {
    let name = species_name(state, species).unwrap_or("unknown");
    let population = population_estimate(state, species);
    format!("{name} ({population})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::EventDraft;
    use crate::event::append;
    use crate::nature::predation::{INJURY_ON_CAPTURE_BP, predation_payload};
    use crate::state::{Region, SpeciesRecord, WorldState};
    use world_domain::{EntityKind, KindId, Tick};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn world() -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 11;
        for counter in 1..=2u128 {
            let region = id(EntityKind::Region, counter);
            state.physical.regions.insert(
                region,
                Region {
                    id: region,
                    name: format!("region-{counter}"),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            );
        }
        for (counter, name, trophic) in [(1u128, "grain", 0u8), (2, "grazer", 1), (3, "wolf", 2)] {
            let species = id(EntityKind::CreatureSpecies, counter);
            state.ecology.species.push(SpeciesRecord {
                id: species,
                name: name.to_string(),
                trophic_code: trophic,
            });
        }
        state.ecology.species_count = 3;
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 1), Grams::new(5_000));
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 2), Grams::new(800));
        state
            .ecology
            .biomass
            .insert(id(EntityKind::CreatureSpecies, 3), Grams::new(400));
        state
    }

    #[test]
    fn observing_never_writes_to_the_world() {
        let state = world();
        let before = state.clone();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let views = observe(&state, grain);
        assert!(!views.is_empty());
        assert_eq!(state, before, "observation must not mutate the world");
        // And it is stable: the same world yields the same view.
        assert_eq!(views, observe(&state, grain));
    }

    #[test]
    fn population_is_derived_from_biomass() {
        let state = world();
        let grazer = id(EntityKind::CreatureSpecies, 2);
        assert_eq!(population_estimate(&state, grazer), 80);
        let mut empty = world();
        empty.ecology.biomass.insert(grazer, Grams::ZERO);
        assert_eq!(population_estimate(&empty, grazer), 0);
        assert!(observe(&empty, grazer).is_empty());
        // An unknown species has no population rather than a panic.
        assert_eq!(
            population_estimate(&state, id(EntityKind::CreatureSpecies, 99)),
            0
        );
        assert!(observe(&state, id(EntityKind::CreatureSpecies, 99)).is_empty());
    }

    #[test]
    fn samples_are_bounded_and_deterministic() {
        let state = world();
        let grain = id(EntityKind::CreatureSpecies, 1);
        let views = observe(&state, grain);
        assert_eq!(views.len(), SAMPLE_PER_SPECIES);
        let mut ids: Vec<EntityId> = views.iter().map(|view| view.id).collect();
        ids.sort();
        let unique = {
            let mut sorted = ids.clone();
            sorted.dedup();
            sorted.len()
        };
        assert_eq!(unique, ids.len(), "individual ids must be distinct");
        assert_eq!(observe(&state, grain), views);
    }

    #[test]
    fn a_sampled_individuals_never_exceed_the_population_total() {
        let mut state = world();
        let grazer = id(EntityKind::CreatureSpecies, 2);
        for biomass in [1i64, 5, 10, 80, 400, 4_000] {
            state.ecology.biomass.insert(grazer, Grams::new(biomass));
            let views = observe(&state, grazer);
            let population = population_estimate(&state, grazer);
            assert!(
                u32::try_from(views.len()).unwrap_or(u32::MAX) <= population.max(1),
                "more sampled individuals than the population estimate"
            );
        }
    }

    #[test]
    fn an_injury_never_writes_a_health_field_and_caps_out() {
        let mut state = world();
        let grazer = id(EntityKind::CreatureSpecies, 2);
        assert_eq!(injury_bp_of(&state, grazer), 0);
        let draft = EventDraft::new(
            KindId::new(super::super::EVENT_KIND_PREDATION).expect("kind"),
            world_domain::EventActor::System(crate::systems::nature_life_system::SYSTEM_ID),
            grazer,
        )
        .with_payload(world_domain::Payload::new(predation_payload(
            id(EntityKind::CreatureSpecies, 3),
            Grams::new(50),
            INJURY_ON_CAPTURE_BP,
            true,
        )));
        append(&mut state, Tick::new(0), &draft).expect("append");
        let injury = injury_bp_of(&state, grazer);
        assert_eq!(injury, INJURY_ON_CAPTURE_BP);
        let views = observe(&state, grazer);
        for view in &views {
            assert_eq!(view.injury_bp, injury);
            assert_eq!(view.effective_health_bp(), (view.health_bp - injury).max(0));
        }
    }

    #[test]
    fn a_degraded_region_makes_its_animals_hungry() {
        let mut state = world();
        let grazer = id(EntityKind::CreatureSpecies, 2);
        let region = super::super::ecology::habitat(&state, grazer).expect("habitat");
        assert_eq!(hunger_bp_of(&state, grazer), 0);
        let draft = EventDraft::new(
            KindId::new(super::super::EVENT_KIND_ENVIRONMENT_DEGRADE).expect("kind"),
            world_domain::EventActor::System(crate::systems::nature_world_system::SYSTEM_ID),
            region,
        )
        .with_payload(world_domain::Payload::new(
            super::super::environment::degrade_payload(50, 1),
        ));
        append(&mut state, Tick::new(0), &draft).expect("append");
        assert_eq!(
            hunger_bp_of(&state, grazer),
            5_000,
            "half degraded, half hungry"
        );
        assert!(
            observe(&state, grazer)
                .iter()
                .all(|view| view.hunger_bp == 5_000)
        );
    }

    #[test]
    fn herd_size_follows_biomass() {
        let mut state = world();
        let wolf = id(EntityKind::CreatureSpecies, 3);
        assert_eq!(observe(&state, wolf)[0].herd_size, 1, "400g is a lone wolf");
        state.ecology.biomass.insert(wolf, Grams::new(5_000));
        assert_eq!(observe(&state, wolf)[0].herd_size, 5);
        state.ecology.biomass.insert(wolf, Grams::new(50_000));
        assert_eq!(observe(&state, wolf)[0].herd_size, 8, "herds cap out");
    }

    #[test]
    fn cards_read_like_headers() {
        let state = world();
        let grazer = id(EntityKind::CreatureSpecies, 2);
        assert_eq!(card_title(&state, grazer), "grazer (80)");
        assert_eq!(trophic_label(&state, grazer), "herbivore");
        assert_eq!(
            trophic_label(&state, id(EntityKind::CreatureSpecies, 3)),
            "carnivore"
        );
        assert_eq!(
            card_title(&state, id(EntityKind::CreatureSpecies, 42)),
            "unknown (0)"
        );
    }

    #[test]
    fn every_view_points_at_a_real_region_and_species() {
        let state = world();
        for species in state.ecology.species.clone() {
            for view in observe(&state, species.id) {
                assert_eq!(view.species, species.id);
                assert!(state.physical.regions.contains_key(&view.region));
                assert_eq!(view.id.kind(), EntityKind::Creature);
                assert!(view.mass > Grams::ZERO);
                assert!((0..=super::super::FULL_SCALE_BP).contains(&view.hunger_bp));
                assert!((0..=super::super::FULL_SCALE_BP).contains(&view.health_bp));
                assert!((0..=MAX_INJURY_BP).contains(&view.injury_bp));
            }
        }
    }
}
