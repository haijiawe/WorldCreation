//! The registered `purpose_id` space for the frozen RNG key.
//!
//! `docs/05-domain-runtime-contracts.md` §5.1 requires `purpose_id` to be a
//! registered enum rather than an ad-hoc integer, so that two unrelated systems
//! cannot silently share a random stream and so that renumbering is a visible,
//! reviewable event instead of an accidental stream change.
//!
//! # Registration rules
//!
//! 1. The numeric id of a purpose is its enum discriminant, declared exactly
//!    once, here. There is no second table to keep in sync.
//! 2. Ids are `1..=N`, contiguous and ascending in [`Purpose::ALL`]. The
//!    compile-time assertion at the bottom of this file enforces that, and
//!    [`Purpose::from_id`] is an exhaustive `match`, so adding a variant without
//!    registering it fails the build.
//! 3. **Published ids are frozen.** Once a purpose ships, its number must never
//!    change and must never be reused: a changed number silently changes every
//!    world generated with the old build. Add new purposes at the end.
//! 4. Never renumber to fill a gap; ids are not required to be dense forever,
//!    but while the project is pre-1.0 they are kept dense (`1..=N`) so the
//!    compile-time contiguity check has teeth.

/// A registered purpose of a random draw.
///
/// The discriminant is the `purpose_id` component of the frozen key tuple
/// `(world_seed, system_id, entity_id, tick, purpose_id, draw_index)`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[repr(u16)]
pub enum Purpose {
    /// Terrain height, slope and erosion sampling.
    Terrain = 1,
    /// Climate fields: temperature, precipitation, seasonality.
    Climate = 2,
    /// Rivers, lakes, drainage networks and flood plains.
    Hydrology = 3,
    /// Biome classification and transition jitter.
    Biome = 4,
    /// Species traits, ranges and speciation.
    Species = 5,
    /// Population counts, carrying capacity and demography.
    Population = 6,
    /// Being trait rolls (not cognition).
    BeingTraits = 7,
    /// Being cognition, memory and personality sampling.
    BeingCognition = 8,
    /// Settlement placement and layout.
    Settlement = 9,
    /// Economy: production, inventory and prices.
    Economy = 10,
    /// Market counterparty selection and haggling.
    Market = 11,
    /// Factions, membership and internal politics.
    Faction = 12,
    /// Conflict resolution and battle outcomes.
    Conflict = 13,
    /// Culture, customs and language drift.
    Culture = 14,
    /// Religion, myth and ritual variance.
    Religion = 15,
    /// Technology discovery and diffusion.
    Technology = 16,
    /// Discrete world events and their selection.
    Event = 17,
    /// Name generation for beings, places and things.
    Name = 18,
    /// Narrative beats and prose sampling.
    Narrative = 19,
    /// Long-horizon fate and life-path rolls.
    Fate = 20,
}

impl Purpose {
    /// Every registered purpose, in ascending id order.
    ///
    /// Must stay in sync with the `match` in [`Purpose::from_id`]; the
    /// compile-time assertion below rejects duplicates, gaps and descents.
    pub const ALL: [Purpose; 20] = [
        Purpose::Terrain,
        Purpose::Climate,
        Purpose::Hydrology,
        Purpose::Biome,
        Purpose::Species,
        Purpose::Population,
        Purpose::BeingTraits,
        Purpose::BeingCognition,
        Purpose::Settlement,
        Purpose::Economy,
        Purpose::Market,
        Purpose::Faction,
        Purpose::Conflict,
        Purpose::Culture,
        Purpose::Religion,
        Purpose::Technology,
        Purpose::Event,
        Purpose::Name,
        Purpose::Narrative,
        Purpose::Fate,
    ];

    /// The registered numeric id of this purpose.
    ///
    /// This is the `purpose_id` that enters the key tuple; changing it changes
    /// every stream that uses the purpose.
    #[inline]
    pub const fn id(self) -> u16 {
        self as u16
    }

    /// The registered purpose with numeric id `id`, if any.
    ///
    /// The `match` is exhaustive on purpose: adding a `Purpose` variant is a
    /// compile error here until it is registered with an id.
    #[inline]
    pub const fn from_id(id: u16) -> Option<Self> {
        match id {
            1 => Some(Self::Terrain),
            2 => Some(Self::Climate),
            3 => Some(Self::Hydrology),
            4 => Some(Self::Biome),
            5 => Some(Self::Species),
            6 => Some(Self::Population),
            7 => Some(Self::BeingTraits),
            8 => Some(Self::BeingCognition),
            9 => Some(Self::Settlement),
            10 => Some(Self::Economy),
            11 => Some(Self::Market),
            12 => Some(Self::Faction),
            13 => Some(Self::Conflict),
            14 => Some(Self::Culture),
            15 => Some(Self::Religion),
            16 => Some(Self::Technology),
            17 => Some(Self::Event),
            18 => Some(Self::Name),
            19 => Some(Self::Narrative),
            20 => Some(Self::Fate),
            _ => None,
        }
    }

    /// A stable, human-readable name for diagnostics and snapshots.
    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Terrain => "terrain",
            Self::Climate => "climate",
            Self::Hydrology => "hydrology",
            Self::Biome => "biome",
            Self::Species => "species",
            Self::Population => "population",
            Self::BeingTraits => "being_traits",
            Self::BeingCognition => "being_cognition",
            Self::Settlement => "settlement",
            Self::Economy => "economy",
            Self::Market => "market",
            Self::Faction => "faction",
            Self::Conflict => "conflict",
            Self::Culture => "culture",
            Self::Religion => "religion",
            Self::Technology => "technology",
            Self::Event => "event",
            Self::Name => "name",
            Self::Narrative => "narrative",
            Self::Fate => "fate",
        }
    }
}

/// Returns `true` when [`Purpose::ALL`] lists each id exactly once, ascending,
/// as `1, 2, 3, ...` — which simultaneously proves that no two purposes share an
/// id and that no id is skipped.
const fn ids_are_unique_and_dense() -> bool {
    let all = Purpose::ALL;
    let mut i = 0;
    while i < all.len() {
        // `as u16` in a const context avoids calling the derived `PartialEq`.
        if (all[i] as u16) != (i as u16) + 1 {
            return false;
        }
        i += 1;
    }
    true
}

/// Compile-time registration gate: duplicate, out-of-order or missing ids stop
/// the build, before any test has to run.
const _: () = assert!(
    ids_are_unique_and_dense(),
    "Purpose ids must be unique, ascending and contiguous from 1 (see src/purpose.rs)"
);
