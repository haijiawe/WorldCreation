//! The system that lets a being act without a model.
//!
//! [`CognitionSystem`] runs in [`Stage::DecideLocal`], right after
//! [`crate::systems::movement_system`], and writes an intent for every living being that does
//! not already have one *for this tick*. It is the reason a world keeps moving when
//! `world-ai` is offline, rate-limited or simply not configured for the run.
//!
//! # The one rule that matters
//!
//! ```text
//! if society.intents_decided_at[being] == Some(current_tick) { skip }
//! ```
//!
//! [`crate::state::Society::intents_decided_at`] is written by
//! [`crate::change::Mutation::SetBeingIntent`] whichever channel landed it, so this single
//! comparison covers both failure modes the batch exists to prevent:
//!
//! * **A model proposal earlier in the same tick.** [`crate::proposal::SYSTEM_PROPOSAL_INTAKE`]
//!   lands an intent and stamps the tick; cognition then skips that being, so the model's
//!   choice survives the tick it was made for. Deciding unconditionally would overwrite it.
//! * **An intent left over from an earlier tick.** The stamp says `N - 1`, not `N`, so
//!   cognition decides again and the stale intent is replaced. Skipping whenever an intent
//!   merely *exists* would leave the being frozen on its first decision forever, because the
//!   map is never cleared.
//!
//! # What one visit writes
//!
//! Per being, at most four mutations, each with its own reason:
//!
//! * [`crate::change::Mutation::SetBeingIntent`] — the decision itself, from
//!   [`crate::cognition::decide_intent`];
//! * [`crate::change::Mutation::SetMindGoal`] — only when the derived goal differs from the
//!   stored one, from [`crate::cognition::derive_goal`]. Goals are coarser than intents; they
//!   make [`crate::cognition::Goal::Belong`] reachable without an author, which is what turns
//!   a crowd into a society;
//! * [`crate::change::Mutation::PushMemory`] — at most one recollection per being per tick,
//!   from [`crate::cognition::observe_memory`];
//! * no mood write: the applier refreshes [`crate::cognition::Mind::mood`] whenever a mind
//!   write lands (see [`crate::cognition`] for why mood has no mutation of its own).
//!
//! # Why it is serial
//!
//! `parallel_safe: false`. It reads four lenses and writes two of them, and it deliberately
//! conflicts with [`crate::systems::movement_system`] on [`StateLens::Society`] in the same
//! stage: movement reads the intent cognition may write, and pretending otherwise would hide
//! a real serial dependency behind a declaration. [`crate::registry::SystemRegistry`] rejects
//! that pair if either side claims to be parallel safe, which is exactly the guard wanted.

use world_domain::{Stage, StateLens, SystemId, SystemMetaDescriptor, Tick};

use crate::change::{ChangeSet, Mutation};
use crate::cognition::{
    Crowd, SYSTEM_COGNITION, decide_intent_with, derive_goal_with, observe_memory,
};
use crate::error::SystemError;
use crate::system::System;
use crate::system::SystemContext;

/// The id of this system: `15`.
///
/// It lives in [`crate::cognition::SYSTEM_COGNITION`] because [`crate::applier`] needs the
/// number to authorise `SetBeingIntent` without depending on the system type.
pub const SYSTEM_ID: SystemId = SYSTEM_COGNITION;

/// Declares what this system reads, writes and how often it runs.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::DecideLocal,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Economy,
        StateLens::Narrative,
    ],
    &[StateLens::Society, StateLens::Narrative],
    world_domain::Cadence::EVERY_TICK,
    world_domain::SchemaVersion::CURRENT,
    false,
);

/// Decides an intent for every being the model did not speak for this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CognitionSystem;

impl CognitionSystem {
    /// Creates the system. It holds no state; the world state carries everything.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for CognitionSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    /// Decides for `cx.state`, appending the mutations to `out`.
    ///
    /// # Errors
    ///
    /// Never, today: every decision is total and every write it proposes is a value the
    /// applier accepts. The signature stays fallible because [`System`] requires it and
    /// because a future rule (a resource cap, a cooldown) may need to refuse.
    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // `cx.tick` and `state.meta.tick` are equal by construction — the applier refuses a
        // change set whose tick disagrees with the state. Reading the context's tick keeps
        // the "this tick" comparison explicit rather than implying the state is the clock.
        let tick = cx.tick;
        // `alive_count_at`/`neighbours_alive` are O(beings) scans, so asking them once per
        // being made this system O(beings x beings) per tick. The counts cannot change while
        // `run` is on the stack — the applier lands the change set after it returns — so one
        // index serves the whole loop and every decision is unchanged bit for bit.
        let crowd = Crowd::of(cx.state);
        for record in cx.state.society.beings.values() {
            // A dead being does not act, and stamping an intent on it would make the
            // alive/dead distinction invisible in the intent map. Its mind is left alone:
            // memories are not deleted when its owner dies.
            if !record.alive {
                continue;
            }
            if cx.state.society.intent_decided_at(record.id) == Some(tick) {
                continue;
            }

            let intent = decide_intent_with(cx.state, &crowd, record.id, tick);
            out.push(Mutation::SetBeingIntent {
                id: record.id,
                intent,
            });

            let goal = derive_goal_with(cx.state, &crowd, record.id, tick);
            let stored = cx
                .state
                .narrative
                .minds
                .get(&record.id)
                .map(|mind| mind.goal);
            if stored != Some(goal) {
                out.push(Mutation::SetMindGoal {
                    id: record.id,
                    goal,
                });
            }

            if let Some(memory) = observe_memory(cx.state, record.id, tick, intent) {
                out.push(Mutation::PushMemory {
                    id: record.id,
                    memory,
                });
            }
        }
        Ok(())
    }
}

/// The tick a being's intent was decided on, for diagnostics and tests.
///
/// Lives here rather than on the state so readers do not have to remember which map holds the
/// stamp; it is a plain projection of [`crate::state::Society::intents_decided_at`].
#[must_use]
pub fn decided_at(state: &crate::state::WorldState, being: world_domain::EntityId) -> Option<Tick> {
    state.society.intent_decided_at(being)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, BeingIntent, EntityId, EntityKind};

    use super::*;
    use crate::change::ChangeSet;
    use crate::state::{Being, WorldState};

    fn being(id: u32) -> EntityId {
        EntityId::from_parts(EntityKind::Being, u128::from(id)).expect("being id")
    }

    fn state() -> WorldState {
        let mut state = WorldState::default();
        let location = EntityId::from_parts(EntityKind::Location, 1).expect("location id");
        state.physical.locations.insert(
            location,
            crate::state::Location {
                id: location,
                region: EntityId::from_parts(EntityKind::Region, 1).expect("region id"),
                name: "Field".to_string(),
                food_stock: world_domain::Grams::new(10),
                food_capacity: world_domain::Grams::new(100),
                regen_per_tick: world_domain::Grams::new(1),
            },
        );
        state.society.beings.insert(
            being(1),
            Being {
                id: being(1),
                name: "Ada".to_string(),
                location,
                hunger: BasisPoints::new(9_000),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        }
    }

    #[test]
    fn a_hungry_being_forages_for_itself() {
        let state = state();
        let mut out = ChangeSet::new();
        CognitionSystem::new()
            .run(&context(&state), &mut out)
            .expect("run");
        assert!(out.iter().any(|mutation| matches!(
            mutation,
            Mutation::SetBeingIntent {
                intent: BeingIntent::Forage,
                ..
            }
        )));
    }

    #[test]
    fn a_being_already_decided_this_tick_is_skipped() {
        let mut state = state();
        state.society.intents.insert(being(1), BeingIntent::Rest);
        state
            .society
            .intents_decided_at
            .insert(being(1), state.meta.tick);
        let mut out = ChangeSet::new();
        CognitionSystem::new()
            .run(&context(&state), &mut out)
            .expect("run");
        assert!(
            out.is_empty(),
            "a being whose intent was already decided this tick must be left alone, got {out:?}"
        );
    }

    #[test]
    fn a_stale_intent_is_replaced() {
        let mut state = state();
        // A tick strictly greater than zero, so "stamped on the previous tick" is
        // distinguishable from "stamped this tick": at tick 0 `saturating_sub(1)` is still 0
        // and the two cases would coincide.
        state.meta.tick = Tick::new(5);
        state.society.intents.insert(being(1), BeingIntent::Idle);
        state
            .society
            .intents_decided_at
            .insert(being(1), Tick::new(4));
        let mut out = ChangeSet::new();
        CognitionSystem::new()
            .run(&context(&state), &mut out)
            .expect("run");
        assert!(out.iter().any(|mutation| matches!(
            mutation,
            Mutation::SetBeingIntent {
                intent: BeingIntent::Forage,
                ..
            }
        )));
    }

    #[test]
    fn a_dead_being_is_never_decided_for() {
        let mut state = state();
        if let Some(record) = state.society.beings.get_mut(&being(1)) {
            record.alive = false;
        }
        let mut out = ChangeSet::new();
        CognitionSystem::new()
            .run(&context(&state), &mut out)
            .expect("run");
        assert!(out.is_empty(), "the dead do not act, got {out:?}");
    }
}
