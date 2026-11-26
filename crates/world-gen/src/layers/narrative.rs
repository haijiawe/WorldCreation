//! L6 — narrative: historical beats and fate anchors, never prose.
//!
//! ### Interface contract (do not rename)
//!
//! [`Narrative`] carries counts only. L6 is the layer allowed to *talk about*
//! stories, but the story text does not belong in simulation state (see
//! `docs/05-domain-runtime-contracts.md` §2.3 on what may enter `WorldState`), so
//! this layer emits two integers and nothing else. The only strings anywhere near
//! L6 are society names, and those are minted by [`crate::layers::civilization`],
//! not here.
//!
//! # What this layer decides, and how
//!
//! L6 is a **pure derivation**: it opens no RNG stream and reads no clock, so a
//! world's narrative skeleton is a function of L0..L5 and the recipe. Two runs of
//! the same seed therefore produce byte-identical [`Narrative`] bytes.
//!
//! ## 1. `event_count` — derived historical beats
//!
//! A world without an organised society has no history to speak of, so
//! `event_count = 0` whenever [`Civilization::society`] is [`None`]. Note that such
//! a world may still have sapients (see the L5 predicate) — it simply has no
//! polities to record.
//!
//! Otherwise the count is a sum of independent, documented beats:
//!
//! ```text
//! event_count = FOUNDING_BEAT                                  1
//!             + civilization.technology.max_level             0 .. 8
//!             + population_scale_beats(population)            0 .. 6
//!             + min(climate.zones.len(), MAX_CLIMATE_BEATS)   0 .. 8
//!             + min(sapients, MAX_SAPIENT_BEATS)              0 .. 4
//!             + MIND_BEAT     (L4→L5 feedback edge)           0 .. 1
//!             + INDUSTRY_BEAT (L5→L3/L2 feedback edge)        0 .. 2
//! ```
//!
//! * **Founding.** Any society has an origin beat.
//! * **Technology beats** — one per discovered technology, straight from L5: a
//!   society that writes, smelts and builds engines has more milestones.
//! * **Population scale beats** — one per full order of magnitude above
//!   [`POPULATION_BEATS_FLOOR`] (100 people), capped at
//!   [`POPULATION_BEATS_CAP`] six beats (a hundred million). Growth produces
//!   history; past that point the extra digits are not extra story.
//! * **Environment beats** — one per climate zone, capped at
//!   [`MAX_CLIMATE_BEATS`]: a world with fifteen climates has more frontiers than
//!   a one-climate iceball. This is a statement about the world's variety, not
//!   about its people.
//! * **Sapient beats** — one per sapient species, capped at
//!   [`MAX_SAPIENT_BEATS`]: several peoples means contact, trade and conflict.
//! * **`MIND_BEAT`** — the L4→L5 feedback edge from
//!   [`crate::pipeline::derive_cross_layer_feedback`]: a mind with fire use or
//!   manipulators can *change* its world, which is itself a beat. L6 re-derives
//!   the predicate locally rather than reading the feedback, because
//!   `derive_cross_layer_feedback` runs after L6 in [`crate::pipeline::generate`].
//! * **`INDUSTRY_BEAT`** — the L5→L3/L2 feedback edge: a society above
//!   [`INDUSTRIAL_POPULATION_THRESHOLD`] that has discovered
//!   [`TechId::SteamPower`] gets two extra beats (industrialisation, and the
//!   landscape change it causes). Same re-derivation note as above.
//!
//! All additions are saturating, so the count cannot wrap; it is a `u32` and the
//! theoretical maximum is far below `u32::MAX`.
//!
//! ## 2. `fate_anchor_count` — causal, not demographic
//!
//! ```text
//! fate_anchor_count = recipe.fate_anchors_count
//!                     if meta.causality.determinism == Determinism::FateAnchored
//!                        && meta.causality.fate_anchors
//!                     else 0
//! ```
//!
//! Fate anchors are a property of the *world's causality*, not of whether a
//! society happens to exist, so this half of [`Narrative`] is deliberately
//! independent of L5: a fate-anchored world with no society still gets its
//! anchors, and a statistically-determined world gets none even with a thriving
//! civilisation. Both flags are required: `determinism` names the *kind* of
//! causality, and `fate_anchors` says whether that causality actually placed
//! anchors. The two agree in every archetype today (L0 sets them together), and
//! requiring both means a future archetype that wants fateful *statistics* cannot
//! silently mint anchors.
//!
//! The count is copied, never exceeded, so `fate_anchor_count <=
//! recipe.fate_anchors_count` holds by construction.
//!
//! ## 3. Errors
//!
//! Exactly one, and it is an inconsistency, not a judgement about the world:
//! [`GenError::Invariant`] when [`Civilization::society`] is `Some` but its
//! population is `0`. L5 guarantees at least [`MIN_SOCIETY_POPULATION`], so this
//! can only fire for a hand-built [`Civilization`]; emitting `event_count > 0` for
//! a polity of nobody would be the alternative, and that would be a lie.
//!
//! ## 4. What L6 does not read
//!
//! `celestial` and `geology` are in the signature because the frozen call site
//! passes them, but the narrative is about people: stars and volcanoes are
//! already priced into L3's [`Climate`] and L4's [`Biosphere`], and re-counting
//! them here would double-book the same world. They are underscore-bound and
//! documented rather than removed, because the signature is frozen.
//!
//! [`MIN_SOCIETY_POPULATION`]: crate::layers::civilization::MIN_SOCIETY_POPULATION
//! [`TechId::SteamPower`]: crate::layers::civilization::TechId::SteamPower

use serde::{Deserialize, Serialize};

use crate::config::{Determinism, ResolvedRecipe};
use crate::error::GenError;
use crate::layers::biosphere::Biosphere;
use crate::layers::celestial::CelestialSystem;
use crate::layers::civilization::{Civilization, TechId};
use crate::layers::climate::Climate;
use crate::layers::geology::Geology;
use crate::layers::meta::MetaPhysics;
use crate::types::Layer;

/// L6 output: the world's narrative skeleton.
///
/// Field order is the encoding order: append, never reorder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Narrative {
    /// Number of historical events.
    pub event_count: u32,
    /// How many fate anchors were placed. Never exceeds the recipe's
    /// `fate_anchors_count`.
    pub fate_anchor_count: u16,
}

/// The beat every society gets for existing.
pub const FOUNDING_BEAT: u32 = 1;

/// Population must reach `10^POPULATION_BEATS_FLOOR` = 100 before size alone
/// contributes a beat.
pub const POPULATION_BEATS_FLOOR: u32 = 2;

/// At most six population-scale beats, i.e. up to `10^8` people.
pub const POPULATION_BEATS_CAP: u32 = 6;

/// At most eight climate-zone beats.
pub const MAX_CLIMATE_BEATS: u32 = 8;

/// At most four sapient-species beats.
pub const MAX_SAPIENT_BEATS: u32 = 4;

/// The beat awarded when the first sapient can change its world (fire use or
/// manipulators) — the L4→L5 feedback edge.
pub const MIND_BEAT: u32 = 1;

/// The beats awarded for industrialisation — the L5→L3/L2 feedback edge.
pub const INDUSTRY_BEAT: u32 = 2;

/// Population above which the industrialisation edge can fire; identical to the
/// threshold in [`crate::pipeline::derive_cross_layer_feedback`].
pub const INDUSTRIAL_POPULATION_THRESHOLD: u64 = 1_000_000;

/// Builds L6.
///
/// # Errors
///
/// [`GenError::Invariant`] when a society exists with zero population — see the
/// module documentation. A harsh or society-less world is never an error: it
/// simply has fewer (or no) beats.
pub fn build(
    recipe: &ResolvedRecipe,
    meta: &MetaPhysics,
    _celestial: &CelestialSystem,
    _geology: &Geology,
    climate: &Climate,
    biosphere: &Biosphere,
    civilization: &Civilization,
) -> Result<Narrative, GenError> {
    let event_count = match civilization.society.as_ref() {
        None => 0,
        Some(society) if society.population == 0 => {
            return Err(GenError::Invariant {
                layer: Layer::Narrative,
                rule: "a society always has at least one member",
            });
        }
        Some(society) => event_count_for(society.population, climate, biosphere, civilization),
    };

    Ok(Narrative {
        event_count,
        fate_anchor_count: fate_anchor_budget(recipe, meta),
    })
}

/// The beat-count formula from the module docs.
fn event_count_for(
    population: u64,
    climate: &Climate,
    biosphere: &Biosphere,
    civilization: &Civilization,
) -> u32 {
    let technology_beats = u32::from(civilization.technology.max_level);
    let climate_beats = count_beats(climate.zones.len(), MAX_CLIMATE_BEATS);
    let sapient_beats = count_beats(biosphere.sapient_species.len(), MAX_SAPIENT_BEATS);

    FOUNDING_BEAT
        .saturating_add(technology_beats)
        .saturating_add(population_scale_beats(population))
        .saturating_add(climate_beats)
        .saturating_add(sapient_beats)
        .saturating_add(mind_beat(biosphere))
        .saturating_add(industry_beat(population, civilization))
}

/// `min(value, cap)` as a `u32`, saturating an absurd length instead of wrapping.
fn count_beats(value: usize, cap: u32) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX).min(cap)
}

/// One beat per full order of magnitude above [`POPULATION_BEATS_FLOOR`], capped.
///
/// `population` is at least 1 here, so `ilog10` is defined.
fn population_scale_beats(population: u64) -> u32 {
    population
        .ilog10()
        .saturating_sub(POPULATION_BEATS_FLOOR)
        .min(POPULATION_BEATS_CAP)
}

/// The L4→L5 feedback edge: a sapient that can act on its world makes history.
fn mind_beat(biosphere: &Biosphere) -> u32 {
    if biosphere
        .first_sapient()
        .is_some_and(|sapient| sapient.fire_use || sapient.manipulators)
    {
        MIND_BEAT
    } else {
        0
    }
}

/// The L5→L3/L2 feedback edge: industry above the population threshold.
fn industry_beat(population: u64, civilization: &Civilization) -> u32 {
    if population > INDUSTRIAL_POPULATION_THRESHOLD
        && civilization.has_technology(TechId::SteamPower)
    {
        INDUSTRY_BEAT
    } else {
        0
    }
}

/// The fate-anchor rule from the module docs: causality decides, not demography.
fn fate_anchor_budget(recipe: &ResolvedRecipe, meta: &MetaPhysics) -> u16 {
    let causality = &meta.causality;
    if causality.determinism == Determinism::FateAnchored && causality.fate_anchors {
        recipe.fate_anchors_count
    } else {
        0
    }
}
