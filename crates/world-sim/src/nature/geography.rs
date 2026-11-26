//! Geography and territory: where a region sits, what terrain it carries, who claims it, and
//! how much of its carrying capacity its locations may consume.
//!
//! Regions have no coordinates in [`crate::state::Region`], so the natural layer derives a
//! stable site from the region id itself: the entity counter is laid out on a
//! [`SITE_GRID_WIDTH`]-wide grid. That is enough for the two questions the layer asks —
//! *are these two regions neighbours* (migration and territory expansion are adjacency
//! gated) and *is this region coastal* (a hazard gate) — while keeping the answer a pure
//! function of state, so it survives a snapshot round trip and a replay.

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, Grams};

use crate::nature::{EVENT_KIND_TERRITORY_CLAIM, PayloadReader, payload_entity, recent_events_of};
use crate::state::WorldState;

/// How many region sites fit on one row of the derived site grid.
pub const SITE_GRID_WIDTH: u32 = 8;

/// The altitude (in the `0..=99` band) below which a site counts as water-adjacent.
pub const COASTAL_ALTITUDE: u8 = 20;

/// The exclusive altitude bound of plains; above it the site is forest.
pub const PLAINS_ALTITUDE: u8 = 45;

/// The exclusive altitude bound of forest; above it the site is mountains.
pub const FOREST_ALTITUDE: u8 = 65;

/// The exclusive altitude bound of mountains; above it the site is swamp.
pub const MOUNTAINS_ALTITUDE: u8 = 80;

/// The exclusive altitude bound of swamp; above it the site is volcanic.
pub const SWAMP_ALTITUDE: u8 = 90;

/// The coarsest terrain band a region can carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terrain {
    /// Water-adjacent: low altitude, or next to a low-altitude neighbour.
    Coastal,
    /// Open ground, the default farmland and flood terrain.
    Plains,
    /// Wooded ground.
    Forest,
    /// High ground; volcanoes only erupt here.
    Mountains,
    /// Wetland: floods, poor footing.
    Swamp,
    /// Volcanic ground.
    Volcanic,
}

impl Terrain {
    /// Every terrain band, in code order.
    pub const ALL: [Self; 6] = [
        Self::Coastal,
        Self::Plains,
        Self::Forest,
        Self::Mountains,
        Self::Swamp,
        Self::Volcanic,
    ];

    /// The stable code of the band.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Coastal => 0,
            Self::Plains => 1,
            Self::Forest => 2,
            Self::Mountains => 3,
            Self::Swamp => 4,
            Self::Volcanic => 5,
        }
    }

    /// The stable spelling of the band.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Coastal => "coastal",
            Self::Plains => "plains",
            Self::Forest => "forest",
            Self::Mountains => "mountains",
            Self::Swamp => "swamp",
            Self::Volcanic => "volcanic",
        }
    }

    /// Looks a band up by code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Coastal),
            1 => Some(Self::Plains),
            2 => Some(Self::Forest),
            3 => Some(Self::Mountains),
            4 => Some(Self::Swamp),
            5 => Some(Self::Volcanic),
            _ => None,
        }
    }

    /// Returns `true` for terrain a flood can reach.
    #[must_use]
    pub const fn floods(self) -> bool {
        matches!(
            self,
            Self::Plains | Self::Swamp | Self::Forest | Self::Coastal
        )
    }

    /// Returns `true` for terrain a volcano can erupt through.
    #[must_use]
    pub const fn erupts(self) -> bool {
        matches!(self, Self::Mountains | Self::Volcanic)
    }
}

/// The low 32 bits of a region's entity counter.
///
/// Region ids are `(Region, counter)` pairs; the counter is the only per-region variation the
/// state carries, so the site layout reads it and nothing else.
#[must_use]
pub fn site_counter(region: EntityId) -> u32 {
    (region.counter() & u128::from(u32::MAX)) as u32
}

/// The derived grid site of a region.
#[must_use]
pub fn site(region: EntityId) -> (u32, u32) {
    let counter = site_counter(region);
    (counter % SITE_GRID_WIDTH, counter / SITE_GRID_WIDTH)
}

/// Returns `true` when the two regions share a grid edge.
///
/// Adjacency is Manhattan distance one on the derived grid: diagonal sites are *not*
/// neighbours. This is the gate for migration and for territory expansion, so the answer has
/// to be a hard geometric fact rather than a similarity threshold.
#[must_use]
pub fn are_adjacent(a: EntityId, b: EntityId) -> bool {
    let (ax, ay) = site(a);
    let (bx, by) = site(b);
    ax.abs_diff(bx) + ay.abs_diff(by) == 1
}

/// The four neighbouring sites of a region, in row-major order.
#[must_use]
pub fn neighbour_sites(region: EntityId) -> [(u32, u32); 4] {
    let (x, y) = site(region);
    [
        (x.wrapping_sub(1), y),
        (x + 1, y),
        (x, y.wrapping_sub(1)),
        (x, y + 1),
    ]
}

/// The regions of `state` adjacent to `region`, in id order.
#[must_use]
pub fn neighbours(state: &WorldState, region: EntityId) -> Vec<EntityId> {
    let sites = neighbour_sites(region);
    state
        .physical
        .regions
        .keys()
        .copied()
        .filter(|other| *other != region && sites.contains(&site(*other)))
        .collect()
}

/// The SplitMix64 finalizer.
///
/// A fixed, well-known integer mixer: the same input always yields the same output on every
/// platform, which is what a derived physical attribute needs. It is a *hash*, not a random
/// source — the world seed is part of the input, so two worlds differ, but one world never
/// changes its mind.
#[must_use]
pub const fn splitmix64(value: u64) -> u64 {
    let mut z = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The derived altitude of a region, in the `0..=99` band.
///
/// Derived from the world seed and the region counter, so terrain is stable across replays and
/// differs between worlds. Altitude is the input to [`terrain`], not state.
#[must_use]
pub fn altitude(state: &WorldState, region: EntityId) -> u8 {
    let seed = state.meta.world_seed ^ u64::from(site_counter(region));
    (splitmix64(seed) % 100) as u8
}

/// The terrain band a bare altitude falls in.
#[must_use]
pub const fn terrain_of_altitude(altitude: u8) -> Terrain {
    if altitude < COASTAL_ALTITUDE {
        Terrain::Coastal
    } else if altitude < PLAINS_ALTITUDE {
        Terrain::Plains
    } else if altitude < FOREST_ALTITUDE {
        Terrain::Forest
    } else if altitude < MOUNTAINS_ALTITUDE {
        Terrain::Mountains
    } else if altitude < SWAMP_ALTITUDE {
        Terrain::Swamp
    } else {
        Terrain::Volcanic
    }
}

/// The terrain of a region.
///
/// Altitude alone would never make a high site coastal, but a high site *next to* the sea is:
/// the neighbour scan is what turns the site grid into a coastline. This is also the cheapest
/// proof that adjacency is load-bearing rather than decorative — remove the neighbour clause
/// and a mountain coast stops being coastal.
#[must_use]
pub fn terrain(state: &WorldState, region: EntityId) -> Terrain {
    let own = terrain_of_altitude(altitude(state, region));
    if own == Terrain::Coastal {
        return Terrain::Coastal;
    }
    let touches_water = neighbours(state, region)
        .into_iter()
        .any(|other| altitude(state, other) < COASTAL_ALTITUDE);
    if touches_water { Terrain::Coastal } else { own }
}

/// The region a location belongs to.
#[must_use]
pub fn region_of_location(state: &WorldState, location: EntityId) -> Option<EntityId> {
    state
        .physical
        .locations
        .get(&location)
        .map(|record| record.region)
}

/// The food capacity a region of each terrain can carry at full health.
///
/// Ordered as [`Terrain::ALL`]. A plain is the breadbasket, a mountain barely feeds anything, and
/// a volcano feeds almost nothing: this ordering is what makes terrain a *cause* rather than a
/// label, because the region capacity the ecology grows against is derived from it.
pub const TERRAIN_CAPACITY_GRAMS: [Grams; 6] = [
    Grams::new(800),
    Grams::new(1_000),
    Grams::new(700),
    Grams::new(300),
    Grams::new(400),
    Grams::new(200),
];

/// The food capacity a region of `terrain` supports before any degradation.
#[must_use]
pub const fn terrain_capacity(terrain: Terrain) -> Grams {
    TERRAIN_CAPACITY_GRAMS[terrain.code() as usize]
}

/// The capacity a region derives from its terrain and its present health.
///
/// `output_bp` is the environment's output modifier (10 000 = untouched, 0 = dead ground), so a
/// degraded region genuinely carries less and the number the ecology grows against moves with it.
#[must_use]
pub fn derived_capacity(terrain: Terrain, output_bp: i32) -> Grams {
    let base = terrain_capacity(terrain).get();
    let scaled = i64::from(output_bp.clamp(0, crate::nature::FULL_SCALE_BP));
    Grams::new(
        base.saturating_mul(scaled)
            .saturating_div(i64::from(crate::nature::FULL_SCALE_BP)),
    )
}

/// The summed food capacity of every location in a region.
#[must_use]
pub fn total_location_capacity(state: &WorldState, region: EntityId) -> Grams {
    let total = state
        .physical
        .locations
        .values()
        .filter(|location| location.region == region)
        .fold(0i64, |sum, location| {
            sum.saturating_add(location.food_capacity.get())
        });
    Grams::new(total)
}

/// Every region whose locations claim more carrying capacity than the region holds.
///
/// This is the CAP-030 resource-boundary invariant, expressed as a check rather than a
/// comment: a region's land can feed at most `food_capacity` grams, so the locations inside it
/// may not promise more. The natural layer repairs violations (see
/// `nature_world_system::rebalance_regions`) instead of ignoring them.
#[must_use]
pub fn resource_boundary_violations(state: &WorldState) -> Vec<(EntityId, Grams, Grams)> {
    let mut violations = Vec::new();
    for (region_id, region) in &state.physical.regions {
        let promised = total_location_capacity(state, *region_id);
        if promised.get() > region.food_capacity.get() {
            violations.push((*region_id, promised, region.food_capacity));
        }
    }
    violations
}

/// The territory currently claimed by each faction, region to claimant.
///
/// Folded from the newest `nature.territory.claim` events in chronological order, so a later
/// claim of the same region replaces an earlier one. Regions whose claim is older than the
/// scan window are reported as unclaimed — see [`crate::nature::EVENT_SCAN_WINDOW`].
#[must_use]
pub fn territorial_claims(state: &WorldState) -> BTreeMap<EntityId, EntityId> {
    let mut newest_first: Vec<(EntityId, EntityId)> =
        recent_events_of(state, EVENT_KIND_TERRITORY_CLAIM)
            .filter_map(|event| {
                let mut reader = PayloadReader::new(event.payload());
                let faction = payload_entity(&mut reader)?;
                Some((event.subject(), faction))
            })
            .collect();
    newest_first.reverse();
    let mut claims = BTreeMap::new();
    for (region, faction) in newest_first {
        claims.insert(region, faction);
    }
    claims
}

/// Returns `true` when `faction` may claim `region`.
///
/// The gate has three clauses, and each one is a separate refusal:
///
/// 1. the claimant must exist as a faction;
/// 2. the region must not already belong to somebody else;
/// 3. expansion must be contiguous — a faction's first claim may fall anywhere, every later
///    claim has to touch land the faction already holds.
#[must_use]
pub fn can_claim(state: &WorldState, faction: EntityId, region: EntityId) -> bool {
    if faction.kind() != EntityKind::Faction || !state.society.factions.contains_key(&faction) {
        return false;
    }
    if !state.physical.regions.contains_key(&region) {
        return false;
    }
    let claims = territorial_claims(state);
    if let Some(holder) = claims.get(&region) {
        return *holder == faction;
    }
    let mut holds_anything = false;
    let mut touches_own_land = false;
    for (held, holder) in &claims {
        if *holder != faction {
            continue;
        }
        holds_anything = true;
        if are_adjacent(*held, region) {
            touches_own_land = true;
            break;
        }
    }
    !holds_anything || touches_own_land
}

/// Scales a mass by `numerator / denominator`, rounding toward zero.
///
/// Integer-only, saturating on overflow: this is the single multiplier used by every transfer,
/// growth and hazard-loss computation in the natural layer, so a conservation identity can be
/// asserted by checking that a loss and the matching gain were produced by the same call.
#[must_use]
pub fn scale_grams(value: Grams, numerator: i64, denominator: i64) -> Grams {
    if denominator <= 0 {
        return Grams::ZERO;
    }
    let scaled = i128::from(value.get()) * i128::from(numerator) / i128::from(denominator);
    let bounded = i64::try_from(scaled).unwrap_or(if scaled.is_negative() {
        i64::MIN
    } else {
        i64::MAX
    });
    Grams::new(bounded)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EventActor, KindId, Payload, SystemId, Tick};

    use super::*;
    use crate::change::EventDraft;
    use crate::society::Faction;
    use crate::state::{Location, Region, WorldState, default_clock};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn region(counter: u128) -> EntityId {
        id(EntityKind::Region, counter)
    }

    fn location(counter: u128, region_id: EntityId, capacity: i64) -> Location {
        Location {
            id: id(EntityKind::Location, counter),
            region: region_id,
            name: format!("location {counter}"),
            food_stock: Grams::ZERO,
            food_capacity: Grams::new(capacity),
            regen_per_tick: Grams::new(1),
        }
    }

    fn state(seed: u64) -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = seed;
        state.meta.clock = default_clock();
        state.meta.tick = Tick::new(0);
        state.physical.primary_planet = Some(id(EntityKind::Planet, 1));
        for counter in 1..=4u128 {
            let region_id = region(counter);
            state.physical.regions.insert(
                region_id,
                Region {
                    id: region_id,
                    name: format!("region {counter}"),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            );
        }
        state
    }

    #[test]
    fn the_site_grid_puts_consecutive_regions_on_one_row() {
        assert_eq!(site(region(1)), (1, 0));
        assert_eq!(site(region(2)), (2, 0));
        assert_eq!(site(region(9)), (1, 1));
    }

    #[test]
    fn adjacency_is_manhattan_one_and_never_self() {
        assert!(are_adjacent(region(1), region(2)));
        assert!(are_adjacent(region(1), region(9)));
        // Diagonal sites are not neighbours.
        assert!(!are_adjacent(region(1), region(10)));
        // Two sites apart on a row.
        assert!(!are_adjacent(region(1), region(3)));
        // A region is never its own neighbour.
        assert!(!are_adjacent(region(1), region(1)));
    }

    #[test]
    fn neighbours_reads_the_state_and_excludes_the_region_itself() {
        let state = state(7);
        assert_eq!(neighbours(&state, region(1)), vec![region(2)]);
        assert_eq!(neighbours(&state, region(2)), vec![region(1), region(3)]);
        // A site with no region on its row neighbours nothing in this state.
        assert!(neighbours(&state, region(40)).is_empty());
    }

    #[test]
    fn altitude_is_stable_per_world_and_differs_between_worlds() {
        let left = state(11);
        let right = state(12);
        assert_eq!(altitude(&left, region(1)), altitude(&left, region(1)));
        assert!(altitude(&left, region(1)) <= 99);
        let left_band: Vec<u8> = (1..=4).map(|c| altitude(&left, region(c))).collect();
        let right_band: Vec<u8> = (1..=4).map(|c| altitude(&right, region(c))).collect();
        assert_ne!(left_band, right_band, "the seed is part of the altitude");
    }

    #[test]
    fn the_altitude_bands_cover_the_whole_range() {
        assert_eq!(terrain_of_altitude(0), Terrain::Coastal);
        assert_eq!(terrain_of_altitude(19), Terrain::Coastal);
        assert_eq!(terrain_of_altitude(20), Terrain::Plains);
        assert_eq!(terrain_of_altitude(44), Terrain::Plains);
        assert_eq!(terrain_of_altitude(45), Terrain::Forest);
        assert_eq!(terrain_of_altitude(64), Terrain::Forest);
        assert_eq!(terrain_of_altitude(65), Terrain::Mountains);
        assert_eq!(terrain_of_altitude(79), Terrain::Mountains);
        assert_eq!(terrain_of_altitude(80), Terrain::Swamp);
        assert_eq!(terrain_of_altitude(89), Terrain::Swamp);
        assert_eq!(terrain_of_altitude(90), Terrain::Volcanic);
        assert_eq!(terrain_of_altitude(99), Terrain::Volcanic);
        for terrain in Terrain::ALL {
            assert_eq!(Terrain::from_code(terrain.code()), Some(terrain));
        }
        assert_eq!(Terrain::from_code(6), None);
    }

    #[test]
    fn a_high_site_next_to_the_sea_is_coastal() {
        // Find a seed where region 1 is high ground and region 2 is below sea level.
        let mut found = None;
        for seed in 0..10_000u64 {
            let state = state(seed);
            let high = altitude(&state, region(1)) >= COASTAL_ALTITUDE;
            let low = altitude(&state, region(2)) < COASTAL_ALTITUDE;
            if high && low {
                found = Some((state, seed));
                break;
            }
        }
        let (state, seed) = found.expect("a seed with a mountain coast exists");
        assert_eq!(
            terrain(&state, region(1)),
            Terrain::Coastal,
            "seed {seed}: altitude {} alone is {:?}, but its neighbour is water",
            altitude(&state, region(1)),
            terrain_of_altitude(altitude(&state, region(1)))
        );
    }

    #[test]
    fn the_resource_boundary_lists_only_regions_whose_locations_overpromise() {
        let mut state = state(3);
        state
            .physical
            .locations
            .insert(id(EntityKind::Location, 1), location(1, region(1), 400));
        state
            .physical
            .locations
            .insert(id(EntityKind::Location, 2), location(2, region(1), 600));
        // 400 + 600 is exactly the 1000 gram region capacity: equality is not a violation.
        state
            .physical
            .locations
            .insert(id(EntityKind::Location, 3), location(3, region(2), 1_000));
        assert_eq!(resource_boundary_violations(&state), Vec::new());

        state
            .physical
            .locations
            .insert(id(EntityKind::Location, 4), location(4, region(1), 1));
        assert_eq!(
            resource_boundary_violations(&state),
            vec![(region(1), Grams::new(1_001), Grams::new(1_000))]
        );
    }

    #[test]
    fn scaling_rounds_toward_zero_and_saturates() {
        assert_eq!(scale_grams(Grams::new(500), 1, 2), Grams::new(250));
        assert_eq!(scale_grams(Grams::new(501), 1, 2), Grams::new(250));
        assert_eq!(scale_grams(Grams::new(500), 2, 1), Grams::new(1_000));
        assert_eq!(scale_grams(Grams::new(500), 1, 0), Grams::ZERO);
        assert_eq!(scale_grams(Grams::new(-500), 1, 2), Grams::new(-250));
        assert_eq!(
            scale_grams(Grams::new(i64::MAX), 10, 1),
            Grams::new(i64::MAX),
            "overflow saturates instead of wrapping"
        );
    }

    #[test]
    fn a_faction_expands_only_onto_its_own_border() {
        let mut state = state(5);
        let faction = id(EntityKind::Faction, 1);
        state.society.factions.insert(
            faction,
            Faction {
                id: faction,
                name: "weavers".to_owned(),
                founded_tick: Tick::new(0),
                strength: BasisPoints::new(1_000),
            },
        );
        // The first claim may fall anywhere.
        assert!(can_claim(&state, faction, region(1)));
        // A non-existent faction cannot claim.
        assert!(!can_claim(&state, id(EntityKind::Faction, 2), region(1)));
        // A being id is not a faction.
        assert!(!can_claim(&state, id(EntityKind::Being, 1), region(1)));
        // An unclaimed, non-adjacent region is still reachable before any claim exists.
        assert!(can_claim(&state, faction, region(4)));
    }

    #[test]
    fn a_claim_records_the_faction_and_blocks_a_second_claim_until_it_is_adjacent() {
        let mut state = state(5);
        let faction = id(EntityKind::Faction, 1);
        let other = id(EntityKind::Faction, 2);
        for claimant in [faction, other] {
            state.society.factions.insert(
                claimant,
                Faction {
                    id: claimant,
                    name: format!("faction {}", claimant.counter()),
                    founded_tick: Tick::new(0),
                    strength: BasisPoints::new(1_000),
                },
            );
        }

        // Region 1 claimed by `faction`; region 2 is adjacent, region 4 is not.
        push_claim(&mut state, region(1), faction, 0);
        let claims = territorial_claims(&state);
        assert_eq!(claims.get(&region(1)), Some(&faction));
        assert!(can_claim(&state, faction, region(2)));
        assert!(!can_claim(&state, faction, region(4)));
        assert!(!can_claim(&state, other, region(1)), "it is taken");
        assert!(can_claim(&state, other, region(3)), "first claim anywhere");
    }

    #[test]
    fn a_later_claim_of_the_same_region_replaces_the_earlier_one() {
        let mut state = state(5);
        let first = id(EntityKind::Faction, 1);
        let second = id(EntityKind::Faction, 2);
        push_claim(&mut state, region(1), first, 0);
        push_claim(&mut state, region(1), second, 1);
        assert_eq!(territorial_claims(&state).get(&region(1)), Some(&second));
    }

    fn push_claim(state: &mut WorldState, subject: EntityId, faction: EntityId, tick: u64) {
        let mut payload = Vec::new();
        payload.extend_from_slice(&faction.raw().to_le_bytes());
        let draft = EventDraft::new(
            KindId::new(EVENT_KIND_TERRITORY_CLAIM).expect("test kind"),
            EventActor::System(SystemId::new(18)),
            subject,
        )
        .with_payload(Payload::new(payload));
        crate::event::append(state, Tick::new(tick), &draft).expect("claim event");
    }
}
