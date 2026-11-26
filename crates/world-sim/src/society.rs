//! Society and civilization: population, factions, stages, and the technology ladder.
//!
//! This module is the **policy half** of JOB-0008. It owns the closed enums
//! ([`CivilizationStage`], [`TechNode`]), the [`Faction`] record, the two population
//! accessors, and every threshold constant the four new systems consult. It holds no
//! behaviour that needs a tick or a change buffer: the systems in
//! [`crate::systems::population_system`], [`crate::systems::faction_system`],
//! [`crate::systems::technology_system`] and
//! [`crate::systems::civilization_stage_system`] read these values and emit mutations.
//!
//! # Where the tech ladder is defined
//!
//! [`TechNode`] is **not** defined here. It is a re-export of `world-domain`'s type, because
//! `world-gen` needs the same ladder and the boundary checker forbids a dependency in either
//! direction. One declaration means one spelling and one numbering: the two sides used to
//! carry a copy each, and their text names had already drifted apart before the copies were
//! merged. A mismatch is now a compile error rather than a silent disagreement.
//!
//! # Integer only
//!
//! Nothing here uses floating point. Every ratio is either an integer division or a named
//! basis-point constant, so two machines with the same seed and the same state produce
//! byte-identical plans.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use world_domain::{BasisPoints, EntityId, EntityKind, Tick};

use crate::state::WorldState;

// ---------------------------------------------------------------------------
// Civilization stages
// ---------------------------------------------------------------------------

/// How far a civilization has organised itself.
///
/// The ordering *is* the progression: [`CivilizationStage::ordinal`] equals the derived
/// discriminant, so "later" and "larger" are the same thing. The value only ever moves
/// forward — [`crate::change::Mutation::SetCivilizationStage`] rejects an equal or smaller
/// stage instead of ignoring it, because a silent no-op hides a broken gate.
///
/// # Wire format
///
/// Human-readable formats (JSON in tests) store [`CivilizationStage::as_str`]; binary
/// formats store [`CivilizationStage::ordinal`] as one byte (postcard). That mirrors what
/// `world-domain`'s internal `closed_enum!` macro does for its own enums; this crate cannot
/// use that macro (it is not exported), so the two impls below repeat the behaviour
/// deliberately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CivilizationStage {
    /// A handful of families with no standing authority.
    #[default]
    Band = 0,
    /// Several bands that recognise a shared descent.
    Tribe = 1,
    /// A ranked society with a chief and inherited position.
    Chiefdom = 2,
    /// A bureaucracy that can tax and write.
    State = 3,
    /// Several states under one authority.
    Empire = 4,
}

impl CivilizationStage {
    /// Every stage, in progression order.
    pub const ALL: [Self; 5] = [
        Self::Band,
        Self::Tribe,
        Self::Chiefdom,
        Self::State,
        Self::Empire,
    ];

    /// Number of stages.
    pub const COUNT: usize = Self::ALL.len();

    /// The stable numeric code, equal to the variant's discriminant.
    #[must_use]
    pub const fn ordinal(self) -> u8 {
        self as u8
    }

    /// The stable lowercase name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Band => "band",
            Self::Tribe => "tribe",
            Self::Chiefdom => "chiefdom",
            Self::State => "state",
            Self::Empire => "empire",
        }
    }

    /// Decodes a numeric code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Band),
            1 => Some(Self::Tribe),
            2 => Some(Self::Chiefdom),
            3 => Some(Self::State),
            4 => Some(Self::Empire),
            _ => None,
        }
    }

    /// Parses the exact lowercase name; anything else is `None`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|stage| stage.as_str() == text)
    }

    /// The stage after this one, or `None` at [`CivilizationStage::Empire`].
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        Self::from_code(self.ordinal() + 1)
    }
}

impl core::fmt::Display for CivilizationStage {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Serialize for CivilizationStage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            serializer.serialize_str(self.as_str())
        } else {
            serializer.serialize_u8(self.ordinal())
        }
    }
}

impl<'de> Deserialize<'de> for CivilizationStage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error as _;

        if deserializer.is_human_readable() {
            let text = String::deserialize(deserializer)?;
            Self::parse(&text)
                .ok_or_else(|| D::Error::custom(format!("unknown civilization stage {text:?}")))
        } else {
            let code = u8::deserialize(deserializer)?;
            Self::from_code(code)
                .ok_or_else(|| D::Error::custom(format!("unknown civilization stage code {code}")))
        }
    }
}

/// Population a stage needs before it can be entered.
///
/// `Band` is the starting stage, so its requirement is `0`: nothing has to happen to be a
/// band.
#[must_use]
pub const fn stage_population_requirement(stage: CivilizationStage) -> u32 {
    match stage {
        CivilizationStage::Band => 0,
        CivilizationStage::Tribe => TRIBE_POPULATION,
        CivilizationStage::Chiefdom => CHIEFDOM_POPULATION,
        CivilizationStage::State => STATE_POPULATION,
        CivilizationStage::Empire => EMPIRE_POPULATION,
    }
}

/// Technology a stage additionally requires, if any.
///
/// The ladder is deliberately *not* the tech prefix: `State` wants `Writing` and does not
/// care about `Metallurgy`, because organisation spreads through paperwork before it spreads
/// through smelting. Only the tech ladder itself is strictly prefix-closed.
#[must_use]
pub const fn stage_tech_requirement(stage: CivilizationStage) -> Option<TechNode> {
    match stage {
        CivilizationStage::Band | CivilizationStage::Tribe => None,
        CivilizationStage::Chiefdom => Some(TechNode::Agriculture),
        CivilizationStage::State => Some(TechNode::Writing),
        CivilizationStage::Empire => Some(TechNode::Metallurgy),
    }
}

/// Returns `true` when the world meets every gate for `stage`.
///
/// Both the population gate and the technology gate must hold. This is the only place the
/// gate is decided, so the system that advances the stage and the tests that check the
/// thresholds cannot disagree.
#[must_use]
pub fn stage_unlocked(state: &WorldState, stage: CivilizationStage) -> bool {
    if population_total(state) < stage_population_requirement(stage) {
        return false;
    }
    match stage_tech_requirement(stage) {
        Some(tech) => state.civilization.discovered.contains(&tech),
        None => true,
    }
}

/// Population required for the first stage above [`CivilizationStage::Band`].
///
/// These four numbers were not calibrated when the ladder was written; they followed the
/// historical shape of the real ladder (tens, hundreds, thousands, tens of thousands). The world
/// this crate actually generates holds far fewer people than that, so JOB-0072 measured what a
/// world can reach before keeping any of them. See [`EMPIRE_POPULATION`] for the measurements and
/// for what was changed.
pub const TRIBE_POPULATION: u32 = 50;

/// Population required for [`CivilizationStage::Chiefdom`].
///
/// JOB-0072 lowered this from `500`. The measurement (sixteen runs of 3,000 ticks: eleven
/// archetypes at seed 1 plus `realistic_earth` at seeds 1-6, on the shipped forty-seven-system
/// registry) found a population ceiling between 3 and 767, and only nine of those sixteen worlds
/// ever passed 500 — leaving no room above it for two more rungs in the same world.
pub const CHIEFDOM_POPULATION: u32 = 200;

/// Population required for [`CivilizationStage::State`].
///
/// JOB-0072 lowered this from `5_000`. No measured world reached even a tenth of that: the
/// largest peaked at 767, so `State` was a rung no world could climb, and `Empire` was further
/// still. Both were decorative.
pub const STATE_POPULATION: u32 = 400;

/// Population required for [`CivilizationStage::Empire`].
///
/// JOB-0072 lowered this from `50_000`. Calibrated against the measured ceilings, not against the
/// historical ladder: the largest world measured (`realistic_earth`, seed 3) peaks at 767, and
/// this rung sits at 85% of that, so an empire is a world that has all but filled its land. Four
/// of the sixteen measured runs reach it.
///
/// The four rungs are therefore `50 / 200 / 400 / 650`: strictly increasing, and each one inside
/// the range a generated world can actually reach. The ladder is still world-scale dependent —
/// it was derived for the fourteen-location worlds of JOB-0072, and a generator that produces
/// larger worlds will have to re-derive it rather than inherit these numbers. Two consequences
/// are deliberate and pinned by tests: a tiny archetype (four locations, fourteen seats) stays a
/// band forever, and the top rung is rare.
pub const EMPIRE_POPULATION: u32 = 650;

// ---------------------------------------------------------------------------
// Technology ladder
// ---------------------------------------------------------------------------

/// One rung of the technology ladder.
///
/// The definition lives in `world-domain` and is re-exported here, because both this crate
/// and `world-gen` need the ladder and the boundary checker forbids a dependency in either
/// direction. This is one type under two names, not two copies:
/// `world_sim::society::TechNode` and `world_gen::layers::civilization::TechId` are the same
/// item, so their spellings and their numbering cannot disagree.
///
/// The ladder is **prefix-closed**: a node can only be discovered once every earlier node
/// has been. [`crate::applier`] enforces that on
/// [`crate::change::Mutation::DiscoverTech`], so a system cannot skip a rung even by
/// accident, and "the world knows `Writing`" really does imply "the world knows `Fire`".
///
/// # Wire format
///
/// Human-readable formats store the stable text name (`"fire"` .. `"spaceflight"`), binary
/// formats store the declared `u8` code (`0` .. `7`). Both come from the single declaration
/// in [`world_domain::tech`]; see there for why the ladder is not defined in this crate.
pub use world_domain::TechNode;

/// Population the world needs before a node can be discovered at all.
///
/// Indexed by [`TechNode::code`]. The first rung is free (`1`: a single being can light a
/// fire); after that every rung needs roughly five times the previous population, so the
/// ladder is paced by demography rather than by chance.
pub const TECH_POPULATION_REQUIREMENT: [u32; TechNode::COUNT] =
    [1, 20, 90, 400, 2_000, 8_000, 30_000, 100_000];

/// Beings that must share one location for a discovery to be possible.
///
/// Discovery needs *contact*: a world of scattered hermits never invents anything, no matter
/// how large its total population is. Only a location holding at least this many living
/// beings can produce a discovery.
pub const TECH_CONTACT_POPULATION: u32 = 10;

/// Population the world needs before a node becomes discoverable.
#[must_use]
pub fn tech_population_requirement(tech: TechNode) -> u32 {
    TECH_POPULATION_REQUIREMENT[usize::from(tech.code())]
}

/// The first node the world has not discovered, in ladder order.
#[must_use]
pub fn next_undiscovered(state: &WorldState) -> Option<TechNode> {
    TechNode::ALL
        .iter()
        .copied()
        .find(|tech| !state.civilization.discovered.contains(tech))
}

// ---------------------------------------------------------------------------
// Factions
// ---------------------------------------------------------------------------

/// An organised group with a durable identity.
///
/// `strength` is **not** a free number: it is derived from membership by
/// [`strength_for_members`], and [`crate::systems::faction_system`] is the only writer.
/// A faction that keeps its name but loses its members loses its strength in the same run.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Faction {
    /// Identity of the faction; its kind is [`EntityKind::Faction`].
    pub id: EntityId,
    /// Deterministic name, built from [`NAME_SYLLABLES`].
    pub name: String,
    /// The tick the faction was founded.
    pub founded_tick: Tick,
    /// Strength in basis points, `0..=10_000`.
    pub strength: BasisPoints,
}

/// Basis points of strength one member contributes.
///
/// 250 bp = 2.5% per member, so **40 members** saturate a faction at
/// [`BasisPoints::HUNDRED_PERCENT`]. Membership beyond that adds no strength: a faction is
/// not made stronger by being merely larger.
pub const STRENGTH_PER_MEMBER_BP: i32 = 250;

/// Hard ceiling on [`Faction::strength`], in basis points.
pub const MAX_FACTION_STRENGTH_BP: i32 = BasisPoints::HUNDRED_PERCENT.get();

/// Most factions a world may hold in this slice.
///
/// The cap keeps the registry cheap and, more importantly, keeps `strength` meaningful:
/// with eight factions the membership partition still puts real people behind each number.
pub const MAX_FACTIONS: usize = 8;

/// Population that must exist for the next faction to found itself.
///
/// A faction needs bodies: the world founds one faction per this many living beings, up to
/// [`MAX_FACTIONS`].
pub const FACTION_FORMATION_POPULATION: u32 = 100;

/// Strength implied by a member count.
///
/// `min(members * STRENGTH_PER_MEMBER_BP, 10_000)`, computed with saturating integer
/// arithmetic so no member count can overflow the conversion.
#[must_use]
pub fn strength_for_members(members: u32) -> BasisPoints {
    let members = i32::try_from(members).unwrap_or(i32::MAX);
    let raw = members.saturating_mul(STRENGTH_PER_MEMBER_BP);
    BasisPoints::new(raw.min(MAX_FACTION_STRENGTH_BP))
}

/// Living beings assigned to the `rank`-th faction when there are `total` factions.
///
/// # The membership rule
///
/// There is no member table, and [`crate::state::Being`] must not grow a `faction` field. So
/// membership is a **pure function of ids**: the factions are ranked by ascending
/// [`EntityId`] (a [`std::collections::BTreeMap`] iteration is already in that order) and a
/// being belongs to the faction whose rank equals
/// `being.id.counter() % total`. Consequences, all deliberate:
///
/// * every living being belongs to exactly one faction, so the partition is total;
/// * no being belongs to two factions, so strengths sum to the whole population;
/// * the answer depends only on ids, so it is stable across runs and machines;
/// * changing the number of factions reshuffles membership, which is what founding a new
///   faction *means* — the new group recruits from every existing one.
#[must_use]
pub fn partition_members(state: &WorldState, rank: usize, total: usize) -> u32 {
    if total == 0 || rank >= total {
        return 0;
    }
    let total = total as u128;
    let rank = rank as u128;
    let count = state
        .society
        .beings
        .values()
        .filter(|being| being.alive && being.id.counter() % total == rank)
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// Living beings assigned to `faction`, or `0` when the faction does not exist.
#[must_use]
pub fn faction_members(state: &WorldState, faction: EntityId) -> u32 {
    let Some(rank) = state.society.factions.keys().position(|id| *id == faction) else {
        return 0;
    };
    partition_members(state, rank, state.society.factions.len())
}

/// The faction `being` belongs to, or `None` when the world holds no factions.
#[must_use]
pub fn faction_of(state: &WorldState, being: EntityId) -> Option<EntityId> {
    let total = state.society.factions.len();
    if total == 0 {
        return None;
    }
    let rank = usize::try_from(being.counter() % total as u128).unwrap_or(0);
    state.society.factions.keys().nth(rank).copied()
}

// ---------------------------------------------------------------------------
// Population
// ---------------------------------------------------------------------------

/// The only population reading for one location: how many beings there are alive.
///
/// Every "population" number in the simulation, in projections and in tests must come from
/// this function or [`population_total`], so that "people" has exactly one definition.
#[must_use]
pub fn population_at(state: &WorldState, location: EntityId) -> u32 {
    let count = state
        .society
        .beings
        .values()
        .filter(|being| being.alive && being.location == location)
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The world's living population: `Σ population_at` in one pass.
#[must_use]
pub fn population_total(state: &WorldState) -> u32 {
    let count = state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// Every location that currently holds at least one living being.
///
/// Returned in ascending [`EntityId`] order, which is the only order anything in this crate
/// is allowed to depend on.
#[must_use]
pub fn occupied_locations(state: &WorldState) -> BTreeSet<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .map(|being| being.location)
        .collect()
}

// ---------------------------------------------------------------------------
// Being id issuance
// ---------------------------------------------------------------------------

/// The next being id this world would issue: one past the highest counter already in use.
///
/// Derived, never stored: [`crate::state::Society::beings`] is the only home of "which being
/// ids exist", and dead beings are kept (with [`crate::state::Being::alive`] `== false`), so
/// the highest counter in the map *is* the highest id ever issued. Deriving instead of storing
/// removes the only way the two could disagree, and removes the need for every materialiser of
/// beings to remember to bump a counter.
///
/// This is the only permitted source of a new being's [`EntityId`]
/// ([`crate::change::Mutation::AddBeing`] is refused unless its id equals this): an id derived
/// from a clock, a hash or a runtime allocator would make replay unreproducible.
#[must_use]
pub fn next_being_id(state: &WorldState) -> EntityId {
    being_id_after(state, 0)
}

/// The id that the `offset`-th birth of one change set must carry.
///
/// `offset` is `0` for the very next being, which is exactly [`next_being_id`]. The offset
/// exists because [`crate::applier::apply`] validates a whole change set against the
/// **pre-tick** state: a tick that produces several births cannot observe the earlier ones
/// landing, so the k-th birth of one change set is checked against `being_id_after(state, k)`
/// on that *same* pre-tick state. That keeps "birth ids are dense, start at one and are never
/// reused" a property of the state rather than a convention of the system that emits them —
/// the caller still cannot choose an id, only take the next ones in order.
///
/// [`crate::state::Society::beings`]`keys().next_back()` is the highest key because a
/// [`std::collections::BTreeMap`] iterates in key order and all beings share the same
/// [`EntityKind`], so key order is counter order. No scan for a maximum is needed.
#[must_use]
pub fn being_id_after(state: &WorldState, offset: u64) -> EntityId {
    let counter = match state.society.beings.keys().next_back() {
        Some(last) => last
            .counter()
            .saturating_add(u128::from(offset))
            .saturating_add(1),
        None => u128::from(offset).saturating_add(1),
    };
    EntityId::from_parts(EntityKind::Being, counter)
        .expect("one past an existing being counter is always a representable being id")
}

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// Syllables a generated name is assembled from.
///
/// The table is short on purpose: names only need to be distinguishable and reproducible,
/// not pretty. Both [`crate::systems::faction_system`] and
/// [`crate::systems::population_system`] draw from it, which is why it lives here rather
/// than in either system.
pub const NAME_SYLLABLES: [&str; 16] = [
    "ka", "lo", "mi", "ra", "su", "te", "vi", "za", "no", "pe", "ru", "shi", "ta", "vo", "mel",
    "dar",
];

/// Syllables per generated name.
pub const NAME_SYLLABLES_PER_NAME: usize = 3;

/// Assembles a name from syllable indices.
///
/// Indices are reduced modulo the table length, so an out-of-range draw can never panic; the
/// first syllable is capitalised so the result reads as a name rather than as a token. The
/// result is ASCII and at most `3 * 3 = 9` bytes, comfortably under the 64-byte limit
/// [`crate::applier`] enforces.
#[must_use]
pub fn compose_name(indices: &[u32]) -> String {
    let mut name = String::with_capacity(indices.len() * 3);
    for (position, index) in indices.iter().enumerate() {
        let slot = (*index as usize) % NAME_SYLLABLES.len();
        let syllable = NAME_SYLLABLES[slot];
        if position == 0 {
            let mut characters = syllable.chars();
            if let Some(first) = characters.next() {
                name.extend(first.to_uppercase());
                name.push_str(characters.as_str());
            }
        } else {
            name.push_str(syllable);
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_round_trip_through_their_codes_and_names() {
        assert_eq!(CivilizationStage::ALL.len(), 5);
        for stage in CivilizationStage::ALL {
            assert_eq!(CivilizationStage::from_code(stage.ordinal()), Some(stage));
            assert_eq!(CivilizationStage::parse(stage.as_str()), Some(stage));
        }
        assert_eq!(CivilizationStage::from_code(5), None);
        assert_eq!(CivilizationStage::parse("Band"), None);
    }

    #[test]
    fn stages_advance_one_step_at_a_time_and_stop_at_the_top() {
        let mut stage = CivilizationStage::Band;
        let mut seen = Vec::new();
        while let Some(next) = stage.next() {
            seen.push(next);
            stage = next;
        }
        assert_eq!(seen, CivilizationStage::ALL[1..].to_vec());
        assert_eq!(stage, CivilizationStage::Empire);
        assert_eq!(stage.next(), None);
    }

    #[test]
    fn the_population_ladder_rises_strictly_and_starts_at_nothing() {
        // The gate is a ladder, so a rung that is not above the one below it is not a rung. This
        // is the test the old numbers would have passed too; it guards the shape, not the values.
        assert_eq!(
            stage_population_requirement(CivilizationStage::Band),
            0,
            "Band is where a world starts, so nothing has to happen to be one"
        );
        let mut previous = 0_u32;
        for stage in &CivilizationStage::ALL[1..] {
            let requirement = stage_population_requirement(*stage);
            assert!(
                requirement > previous,
                "{} needs {requirement}, which is not above the rung below it ({previous})",
                stage.as_str()
            );
            previous = requirement;
        }
    }

    #[test]
    fn every_rung_is_inside_the_range_a_generated_world_reaches() {
        // JOB-0072 measured sixteen worlds (eleven archetypes at seed 1, `realistic_earth` at seeds
        // 1-6, 3,000 ticks each, shipped registry) and the largest peaked at 767 people. The top
        // rung used to be 50,000, which no world could ever reach. This pins the ceiling the
        // calibration was derived from: if a later job raises a threshold past what the generator
        // can hold, that rung is decorative again and this test says so.
        const LARGEST_MEASURED_WORLD: u32 = 767;
        // Bound through locals so this reads as an assertion about a *pair* of values rather than
        // about one constant; the pair is only constant until the next measurement, and making
        // that friction visible is the point of the test.
        let top_rung = EMPIRE_POPULATION;
        let largest_world = LARGEST_MEASURED_WORLD;
        assert!(
            top_rung <= largest_world,
            "the top rung ({top_rung}) is above the largest population measured in a generated \
             world ({largest_world})"
        );
        // And the rungs must not be crowded together either: each one is at least a third above
        // the one below it, so passing a rung means something.
        let mut previous = stage_population_requirement(CivilizationStage::Tribe);
        for stage in &CivilizationStage::ALL[2..] {
            let requirement = stage_population_requirement(*stage);
            assert!(
                requirement * 3 >= previous * 4,
                "{} needs {requirement}, barely above the rung below it ({previous})",
                stage.as_str()
            );
            previous = requirement;
        }
    }

    #[test]
    fn techs_round_trip_and_their_prefixes_grow_by_one() {
        assert_eq!(TechNode::ALL.len(), 8);
        for &tech in TechNode::ALL {
            assert_eq!(TechNode::from_code(tech.code()), Some(tech));
            assert_eq!(TechNode::from_text(tech.as_str()), Some(tech));
            assert_eq!(tech.prerequisites().len(), usize::from(tech.code()));
        }
        assert_eq!(TechNode::Fire.prerequisites(), &[]);
        assert_eq!(
            TechNode::Writing.prerequisites(),
            &[TechNode::Fire, TechNode::Agriculture, TechNode::Metallurgy]
        );
        assert_eq!(TechNode::Spaceflight.next(), None);
    }

    /// The drift that this job exists to remove: `world-sim` and `world-gen` used to declare
    /// the ladder twice, under two names, with two spellings.
    ///
    /// The two declarations are now one type, so the check is a type check: this binding only
    /// compiles while [`TechNode`] *is* `world-domain`'s node. Reintroducing a private copy in
    /// this crate makes `cargo test` fail to build, which is the point — a mismatch is a
    /// compile error, not something a test has to notice at runtime.
    ///
    /// The rest of the assertion walks [`TechNode::ALL`] rather than a hand-written list, so
    /// adding a rung on one side only cannot pass: every rung must answer with its own
    /// position and its own text.
    #[test]
    fn the_tech_ladder_is_world_domains_single_definition() {
        let shared: world_domain::TechNode = TechNode::Fire;
        let _: TechNode = world_domain::TechNode::Spaceflight;
        assert_eq!(shared, TechNode::Fire);
        assert_eq!(TechNode::COUNT, world_domain::tech::TechNode::COUNT);

        for (position, tech) in TechNode::ALL.iter().copied().enumerate() {
            assert_eq!(
                usize::from(tech.code()),
                position,
                "{} does not sit at ladder position {position}",
                tech.as_str()
            );
            assert_eq!(TechNode::from_code(tech.code()), Some(tech));
            assert_eq!(
                world_domain::tech::TechNode::from_text(tech.as_str()),
                Some(tech),
                "{} has no matching text name in the shared definition",
                tech.as_str()
            );
        }
    }

    #[test]
    fn strength_is_capped_at_full() {
        assert_eq!(strength_for_members(0).get(), 0);
        assert_eq!(strength_for_members(1).get(), 250);
        assert_eq!(strength_for_members(40).get(), 10_000);
        assert_eq!(strength_for_members(u32::MAX).get(), 10_000);
    }

    #[test]
    fn generated_names_are_capitalised_and_ascii() {
        assert_eq!(compose_name(&[0, 1, 2]), "Kalomi");
        assert_eq!(compose_name(&[]), "");
        // Out-of-range indices wrap instead of panicking.
        assert_eq!(compose_name(&[16, 16, 16]), compose_name(&[0, 0, 0]));
        assert!(compose_name(&[3, 4, 5]).is_ascii());
    }

    #[test]
    fn the_next_being_id_is_one_past_the_highest_key_and_is_never_stored() {
        // The first being of an empty world is id 1, not 0: `EntityId::from_parts` refuses a
        // zero counter.
        let empty = WorldState::default();
        let first = next_being_id(&empty);
        assert_eq!(first.kind(), EntityKind::Being);
        assert_eq!(first.counter(), 1);
        assert_eq!(being_id_after(&empty, 0).counter(), 1);

        let mut state = WorldState::default();
        let location = EntityId::from_parts(EntityKind::Location, 1).expect("(Location, 1)");
        for counter in 1..=3_u128 {
            let id = EntityId::from_parts(EntityKind::Being, counter).expect("(Being, counter)");
            state.society.beings.insert(
                id,
                crate::state::Being {
                    id,
                    name: String::from("A"),
                    location,
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::new(0),
                    alive: true,
                },
            );
        }

        // One past the highest key already in the map; the map is the only home of that fact.
        assert_eq!(next_being_id(&state).counter(), 4);
        assert_eq!(being_id_after(&state, 0).counter(), 4);
        assert_eq!(being_id_after(&state, 2).counter(), 6);

        // A dead being keeps its record and therefore keeps its id: nothing is ever reused.
        for being in state.society.beings.values_mut() {
            being.alive = false;
        }
        assert_eq!(next_being_id(&state).counter(), 4);
    }
}
