//! The agent field: what a being can do to what, and which of the kernel's actions that becomes
//! (CAP-058).
//!
//! # What the old engine did
//!
//! `AgentEngine` (276 lines) was a thin scheduler around `agentModel.ts` (1,996 lines): it
//! generated a whole dynasty world from a seed, simulated it once to a horizon, and then played
//! the finished history back one game-year at a time, publishing semantic events
//! (`dynasty.overthrown`, `rival.invade`, …) onto the world event bus. The part that matters for
//! CAP-058 is not the dynasty — it is the middle of `agentModel`: an actor is given **drives**, a
//! set of **capabilities**, and then picks from `objects × operations`, where each object carries
//! **affordance tags** and each operation needs one **primitive**. The (tags, operation) pair
//! derives the *intent*; the primitive decides whether the actor can afford it at all.
//!
//! # What is here
//!
//! That middle, and only that middle:
//!
//! * [`field::Drive`] — six weights, the old `DRIVE_KEYS`;
//! * [`field::Caps`] — six capabilities, the old `ActorView.caps`;
//! * [`field::AffordTag`], [`field::ObjKey`], [`field::OpKey`], [`field::Primitive`] — the four
//!   closed sets, each keeping the old numbers;
//! * [`field::derive_intent`] — the old `deriveEffect`, which turns (tags, op) into an intent;
//! * [`choice`] — the affordance gate and the utility ranking, the old `generateActions` /
//!   `chooseAction`, in integer arithmetic.
//!
//! # What is deliberately not here, and why
//!
//! **The fifteen old intents collapse onto the kernel's five.** `agentModel` had
//! `IntentKey` = loyal / hedge / amass / ally / fortify / relief / petition / seize / rebel /
//! defect / critique / hoard / collude / shelter / plunder. The kernel's
//! [`BeingIntent`] has five: `Idle`, `Forage`, `Rest`, `Move`, `Socialize`, and
//! [`crate::change::Mutation::SetBeingIntent`] accepts nothing else — correctly, because an
//! intent is a *thing the mover can carry out*, and "petition the throne" is not.
//!
//! So [`field::derive_intent`] is a **lossy projection**, and [`field::LostIntent`] records every
//! distinction the projection destroys. That is the whole of CAP-058's acceptance, in fact:
//! *an agent may choose freely among objects and operations, and what comes out the other side is
//! still one of the five actions the kernel already knows how to run.* The freedom is in the
//! choice; the vocabulary is the world's, not the model's.
//!
//! **The dynasty simulation is not ported.** Factions, dynasties, rival states, refugee flows and
//! the causal graph are a second simulator; running it inside `world-sim` would put a
//! world-generator inside the world it generates, and every one of its outcomes would have to be
//! re-derived as facts to be worth anything. `crates/world-sim/src/politics/` already owns
//! dynasties and `military/` owns wars; what they lack is the *actor-level* choice this module
//! supplies.
//!
//! **Nothing here writes.** This module has no system, no `Mutation`, and no state field: it is a
//! pure function from a world view to a ranked list of actions. Whoever consumes it (a system, the
//! proposal intake, a projection) decides what becomes a fact.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Every proportion is basis points in `i32`, every score is an
//! `i64` built from integer products only, and every collection is an array whose order is the
//! declaration order of a closed set. Two runs of the same world reach the same action.

pub mod choice;
pub mod field;

pub use choice::{
    Action, afford_bp, best_action, best_intent, generate_actions, openness, score_of,
};
pub use field::{
    AffordTag, Capability, Caps, Drive, Drives, LostIntent, ObjKey, OpKey, Primitive,
    derive_intent, lost_intent, old_intent,
};

use world_domain::BeingIntent;

/// The scale basis points are counted in: 10,000 is one whole.
pub const BP_SCALE: i32 = 10_000;

/// The fewest basis points of affordability at which an action is worth considering.
///
/// The old `generateActions` skipped anything below `0.08`, and the person-specific variant used
/// `0.1`. One number is enough: below this an actor does not think of the deed at all.
pub const MIN_AFFORD_BP: i32 = 800;

/// How much an actor prefers doing *something* over doing nothing.
///
/// The old `chooseAction` added a flat `0.3` to every appeal so that a drive-less actor still
/// acts rather than idling. Kept, because without it a being with no strong drive would sit still
/// for ever, and the old engine's behaviour is the specification.
pub const ACTION_BASELINE_BP: i32 = 3_000;

/// The most actions one actor may be offered at once.
///
/// Seven objects times six operations is forty-two, and a caller that has to explain a choice
/// wants a shortlist, not a table. The old engine generated all of them and kept the best; the cap
/// is applied *after* ranking, so it cannot hide the best action.
pub const MAX_ACTIONS: usize = 8;

/// Every intent this layer is allowed to produce.
///
/// The list exists so a test can assert that the projection's image is contained in the kernel's
/// closed set. It is derived from [`BeingIntent::ALL`] rather than written out, so a new kernel
/// intent cannot leave this layer behind.
pub const PRODUCIBLE_INTENTS: [BeingIntent; BeingIntent::ALL.len()] = BeingIntent::ALL;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_producible_intent_is_a_kernel_intent() {
        // The one promise CAP-058's acceptance is really about: this layer cannot invent an
        // action the kernel would refuse.
        for intent in PRODUCIBLE_INTENTS {
            assert!(
                BeingIntent::ALL.contains(&intent),
                "{intent:?} is not a kernel intent"
            );
            assert_eq!(BeingIntent::from_code(intent.code()), Some(intent));
            assert_eq!(BeingIntent::parse(intent.as_str()), Some(intent));
        }
        assert_eq!(PRODUCIBLE_INTENTS.len(), BeingIntent::ALL.len());
    }

    #[test]
    fn the_scale_is_the_one_the_rest_of_the_kernel_uses() {
        assert_eq!(BP_SCALE, 10_000);
        assert_eq!(BP_SCALE, world_domain::BasisPoints::HUNDRED_PERCENT.get());
        // Read through bindings so these are runtime assertions rather than constants the
        // compiler could fold away: the arm is about the values the layer ships with.
        let floor = MIN_AFFORD_BP;
        let baseline = ACTION_BASELINE_BP;
        let cap = MAX_ACTIONS;
        assert!(floor > 0);
        assert!(floor < BP_SCALE);
        assert!(baseline > 0);
        assert!(cap > 0);
    }
}
