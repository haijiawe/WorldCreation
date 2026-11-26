//! Civilization stage: the ratchet, advanced one rung at a time.
//!
//! A stage is a claim about how a society is organised, and the gates for it are readable
//! numbers ([`crate::society::stage_population_requirement`] and
//! [`crate::society::stage_tech_requirement`]). This system looks for the lowest stage above the
//! current one that the world already satisfies and proposes it.
//!
//! # One rung per run, never a jump
//!
//! Even when a world of fifty thousand already clears every gate up to `Empire`, the system
//! proposes only the next rung. Two reasons, both about the record rather than the mechanics:
//!
//! 1. [`crate::state::Civilization::stage_since`] would otherwise be meaningless — the tick a
//!    world became a chiefdom would never be written down, because it jumped straight past.
//! 2. The applier accepts any strictly higher stage, so a jumping system would be legal. The
//!    one-rung rule is a policy that belongs at the producer, where it can be read.
//!
//! # What it writes
//!
//! At most one [`Mutation::SetCivilizationStage`], and only for a stage strictly above the
//! current one. Never a regression, never a repeat: the applier refuses both, and this system
//! does not offer them in the first place.

use world_domain::{Cadence, SchemaVersion, Stage, StateLens, SystemId, SystemMetaDescriptor};

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::society::{CivilizationStage, stage_unlocked};
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// Identifier of the civilization stage system.
pub const SYSTEM_ID: SystemId = SystemId::new(14);

/// How often the stage is reconsidered, in ticks: once a day at the default clock.
pub const RUN_EVERY_TICKS: u32 = 24;

/// Cadence of the civilization stage system.
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// Static description of the civilization stage system.
///
/// It reads the society (the population behind the population gate) and the civilization (the
/// current stage, and the tech behind the technology gate), and writes only the civilization.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Society, StateLens::Civilization],
    &[StateLens::Civilization],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// Advances the civilization stage when the next rung's gates are met.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CivilizationStageSystem;

impl CivilizationStageSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for CivilizationStageSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        if let Some(stage) = next_reachable_stage(cx.state) {
            out.push(Mutation::SetCivilizationStage { stage });
        }
        Ok(())
    }
}

/// The lowest stage above the current one whose gates the world already meets.
///
/// Ascending order is what makes this the *next* rung rather than the highest reachable one:
/// the first candidate that is unlocked is, by construction, one step up.
#[must_use]
pub fn next_reachable_stage(state: &WorldState) -> Option<CivilizationStage> {
    let current = state.civilization.stage;
    CivilizationStage::ALL
        .iter()
        .copied()
        .filter(|candidate| candidate.ordinal() > current.ordinal())
        .find(|candidate| stage_unlocked(state, *candidate))
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityId, EntityKind, Tick};

    use super::*;
    use crate::society::{TechNode, stage_population_requirement};
    use crate::state::{Being, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state(beings: u32) -> WorldState {
        let mut state = WorldState::default();
        for counter in 1..=u128::from(beings) {
            let being_id = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being_id,
                Being {
                    id: being_id,
                    name: format!("being {counter}"),
                    location: id(EntityKind::Location, 1),
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state
    }

    /// The world with every technology discovered: only the population gate remains.
    fn with_every_tech(mut state: WorldState) -> WorldState {
        for &tech in TechNode::ALL {
            state.civilization.discovered.insert(tech);
        }
        state
    }

    fn context(state: &WorldState, tick: u64) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: Tick::new(tick),
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::new(tick)),
            events: &[],
        }
    }

    fn run(state: &WorldState, tick: u64) -> ChangeSet {
        let mut changes = ChangeSet::new();
        CivilizationStageSystem::new()
            .run(&context(state, tick), &mut changes)
            .expect("civilization stage run");
        changes
    }

    fn proposed(changes: &ChangeSet) -> Option<CivilizationStage> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::SetCivilizationStage { stage } => Some(*stage),
            _ => None,
        })
    }

    #[test]
    fn a_band_of_forty_nine_stays_a_band() {
        assert!(run(&with_every_tech(state(49)), 24).is_empty());
    }

    #[test]
    fn a_band_of_fifty_becomes_a_tribe() {
        assert_eq!(
            proposed(&run(&with_every_tech(state(50)), 24)),
            Some(CivilizationStage::Tribe)
        );
    }

    #[test]
    fn only_a_higher_reachable_stage_is_ever_proposed() {
        // For every current stage, take a population that exactly clears *that* stage's own
        // population gate. A `>=` in the candidate filter would then offer the stage the world
        // is already at, and this test fails.
        for current in CivilizationStage::ALL {
            let beings = stage_population_requirement(current);
            let mut at_gate = with_every_tech(state(beings));
            at_gate.civilization.stage = current;
            let changes = run(&at_gate, 24);
            if let Some(stage) = proposed(&changes) {
                assert!(
                    stage.ordinal() > current.ordinal(),
                    "{stage:?} was proposed over {current:?} at {beings} beings"
                );
            }
            // And one being short of its own gate proposes nothing at all.
            let mut short = with_every_tech(state(beings.saturating_sub(1)));
            short.civilization.stage = current;
            assert!(
                run(&short, 24).is_empty(),
                "{current:?} advanced below its own gate"
            );
        }
    }

    #[test]
    fn a_world_walks_up_one_rung_per_run() {
        // Fifty thousand people with every technology: four runs from Band to Empire, one rung
        // each, and no further run proposes anything.
        let mut state = with_every_tech(state(50_000));
        let mut walked = Vec::new();
        for tick in 1..=6u64 {
            let mut changes = ChangeSet::new();
            CivilizationStageSystem::new()
                .run(&context(&state, tick), &mut changes)
                .expect("civilization stage run");
            match proposed(&changes) {
                Some(stage) => {
                    state.civilization.stage = stage;
                    walked.push(stage);
                }
                None => break,
            }
        }
        assert_eq!(
            walked,
            vec![
                CivilizationStage::Tribe,
                CivilizationStage::Chiefdom,
                CivilizationStage::State,
                CivilizationStage::Empire,
            ]
        );
    }

    #[test]
    fn a_chiefdom_needs_agriculture_not_just_people() {
        let mut state = state(500);
        state.civilization.stage = CivilizationStage::Tribe;
        assert!(
            next_reachable_stage(&state).is_none(),
            "five hundred people without agriculture stay a tribe"
        );
        state.civilization.discovered.insert(TechNode::Fire);
        state.civilization.discovered.insert(TechNode::Agriculture);
        assert_eq!(
            next_reachable_stage(&state),
            Some(CivilizationStage::Chiefdom)
        );
    }

    #[test]
    fn an_empire_is_the_top_of_the_ratchet() {
        let mut state = with_every_tech(state(50_000));
        state.civilization.stage = CivilizationStage::Empire;
        assert!(
            run(&state, 24).is_empty(),
            "there is nothing above an empire to become"
        );
    }

    #[test]
    fn the_registry_accepts_the_civilization_stage_system() {
        let registry =
            crate::registry::SystemRegistry::new(vec![Box::new(CivilizationStageSystem::new())])
                .expect("one valid system");
        assert_eq!(registry.len(), 1);
        assert_eq!(META.cadence.ticks(), RUN_EVERY_TICKS);
        let system = CivilizationStageSystem::new();
        assert!(!system.meta().parallel_safe);
    }
}
