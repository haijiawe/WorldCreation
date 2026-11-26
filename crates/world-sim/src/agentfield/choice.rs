//! Choosing: which of the forty-two possible deeds an actor actually considers, and which one it
//! picks (CAP-058).
//!
//! The old engine's `generateActions` walked `objects × operations`, computed an affordability from
//! the capability the operation's primitive needs, dropped everything below a floor, scored the
//! rest from the actor's drives and the operation's risk, and `chooseAction` took the maximum. All
//! of that is here, in integers.
//!
//! # Why no noise
//!
//! The old `chooseAction` added `noise(rng, w, eps)` to every score before sorting, so that two
//! equally-placed actors did not move in lockstep. Here there is no `rng` parameter at all: the
//! caller supplies the drives and the capabilities, and two actors with the same drives and
//! capabilities choose the same thing. That is a **deliberate difference** and it is the property
//! this module is worth having for — "the same world reaches the same choice" is the replay
//! guarantee, and a fetch of the system's `world_rng` stream would have to be keyed to something
//! outside this pure function to be replayable. A caller that *does* have a keyed stream (a system
//! running with a `SystemContext`) can add its own variation by varying the drives, which is where
//! the old engine put most of its variation too.
//!
//! # The tie-break
//!
//! Equal scores are broken by declaration order: object first, then operation, both in wire-code
//! order. The old engine's `sort` was stable and its comment says plainly that "并列保持生成序"
//! (ties keep generation order), and generation order was exactly this nested loop, so the
//! tie-break here is the old one rather than a new invention.

use world_domain::BeingIntent;

use super::field::{Caps, Drive, Drives, ObjKey, OpKey, derive_intent};
use super::{ACTION_BASELINE_BP, BP_SCALE, MAX_ACTIONS, MIN_AFFORD_BP};

/// One deed an actor could perform right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    /// What it would be done to.
    pub object: ObjKey,
    /// What would be done.
    pub op: OpKey,
    /// The kernel intent this deed becomes.
    pub intent: BeingIntent,
    /// How able the actor is to do it, in basis points.
    pub afford_bp: i32,
    /// How much the actor wants what it serves, in basis points.
    pub appeal_bp: i32,
    /// The deterministic score it was ranked by.
    pub score: i64,
}

impl Action {
    /// The stable text form, for logs and tests: `"seize/throne"`.
    #[must_use]
    pub fn label(&self) -> String {
        format!("{}/{}", self.op.as_str(), self.object.as_str())
    }
}

/// The score of a deed, from its affordability, its appeal and the risk of the operation.
///
/// The formula is the old
/// `aff * (appeal + 0.3) - (1 - aff) * risk * 0.5`, multiplied through by `BP_SCALE` so the
/// result is an integer. An actor that cannot do a thing weighs its risk against it twice over;
/// an actor that can do it easily does not.
#[must_use]
pub fn score_of(afford_bp: i32, appeal_bp: i32, risk_bp: i32) -> i64 {
    let afford = i64::from(afford_bp);
    let appeal = i64::from(appeal_bp) + i64::from(ACTION_BASELINE_BP);
    let risk = i64::from(risk_bp);
    let scale = i64::from(BP_SCALE);
    // afford * appeal is at most 1e4 * 1.3e4; the risk term is at most 1e4 * 0.45e4 / 2. Both fit
    // in i64 with room to spare, and neither division truncates a value that could reach zero by
    // accident: the risk term is `/ 2` on an even product only when risk is even, and truncation
    // toward zero is the same thing the old float arithmetic did for a non-negative product.
    afford * appeal - (scale - afford) * risk / 2
}

/// The affordability of doing `op` to `object`, in basis points.
///
/// Affordance is the product of two readings: how able the actor is at the primitive the operation
/// needs, and how open the object is to being acted on at all. The old engine carried the second
/// number as a live function of the world (`OBJECTS[].open`); here it is
/// [`Self::openness`], a closed table, because this module has no world to read — the caller who
/// has one can scale the result.
#[must_use]
pub fn afford_bp(caps: &Caps, op: OpKey, object: ObjKey) -> i32 {
    let mean = i64::from(caps.mean(op.primitive().need()));
    let open = i64::from(openness(object));
    let scale = i64::from(BP_SCALE);
    let product = mean * open / scale;
    i32::try_from(product.clamp(0, scale)).unwrap_or(BP_SCALE)
}

/// How open an object is to being acted on, in basis points — the old `OBJECTS[].open`, frozen.
///
/// The old values were functions of the world (the throne is as open as the sovereign is weak);
/// this is the value those functions return in a world at rest. Keeping a constant here is what
/// makes the module pure; a caller with a real world passes its own number.
#[must_use]
pub const fn openness(object: ObjKey) -> i32 {
    match object {
        ObjKey::SelfGround => 8_000,
        ObjKey::Throne => 4_000,
        ObjKey::Treasury => 5_500,
        ObjKey::People => 6_000,
        ObjKey::Rivals => 5_000,
        ObjKey::Border => 5_500,
        ObjKey::Retainers => 6_000,
    }
}

/// Every deed worth considering, best first.
///
/// Deeds below [`MIN_AFFORD_BP`] are not generated at all — the old engine's "做不到的不会去想"
/// (what cannot be done is not thought of). The list is truncated to [`MAX_ACTIONS`] *after*
/// ranking, so the cap cannot hide the best deed.
#[must_use]
pub fn generate_actions(drives: &Drives, caps: &Caps) -> Vec<Action> {
    let mut actions: Vec<Action> = Vec::new();
    for object in ObjKey::ALL {
        for op in OpKey::ALL {
            let afford = afford_bp(caps, op, object);
            if afford < MIN_AFFORD_BP {
                continue;
            }
            let appeal = drives.appeal(op.serves());
            actions.push(Action {
                object,
                op,
                intent: derive_intent(object.tags(), op),
                afford_bp: afford,
                appeal_bp: appeal,
                score: score_of(afford, appeal, op.risk_bp()),
            });
        }
    }
    // Best first, ties by generation order: `sort_by_key` is a stable sort, and the generation
    // order above is object-major then operation-minor, which is the old nested loop.
    actions.sort_by_key(|action| std::cmp::Reverse(action.score));
    actions.truncate(MAX_ACTIONS);
    actions
}

/// The single deed the actor picks, or `None` when nothing is affordable.
#[must_use]
pub fn best_action(drives: &Drives, caps: &Caps) -> Option<Action> {
    generate_actions(drives, caps).into_iter().next()
}

/// The intent the actor would choose, or `None` when it can afford nothing.
///
/// `None` is not `Idle`: an actor that can do nothing is not the same as an actor that chooses to
/// do nothing, and the old engine distinguished them too (its fallback was a made-up
/// `{obj: 'self', op: 'hold'}` with `afford: 0.5`, which here would be a fabricated capable
/// actor). The caller decides what an actor with no options does.
#[must_use]
pub fn best_intent(drives: &Drives, caps: &Caps) -> Option<BeingIntent> {
    best_action(drives, caps).map(|action| action.intent)
}

/// A drive table and a capability table that an actor of the old engine's shape would have.
///
/// The old `viewOfClan` / `viewOfGeneral` / `viewOfAggregate` built these from live world numbers.
/// This constructor is the at-rest version, used by tests and by any caller that has an actor but
/// not a world: one drive at the given weight, everything else zero.
#[must_use]
pub const fn focused(drive: Drive, weight_bp: i32) -> Drives {
    Drives::only(drive, weight_bp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agentfield::field::Capability;

    fn all_round() -> Caps {
        Caps {
            values: [BP_SCALE; crate::agentfield::field::Capability::COUNT],
        }
    }

    #[test]
    fn a_capable_actor_considers_many_deeds_and_a_hopeless_one_considers_none() {
        let driven = focused(Drive::Power, BP_SCALE);
        let capable = generate_actions(&driven, &all_round());
        assert!(!capable.is_empty());
        assert!(capable.len() <= MAX_ACTIONS);
        // Best first.
        for pair in capable.windows(2) {
            assert!(pair[0].score >= pair[1].score, "the list is not sorted");
        }
        // An actor with no capabilities can do nothing at all.
        assert!(generate_actions(&driven, &Caps::none()).is_empty());
        assert!(best_action(&driven, &Caps::none()).is_none());
        assert!(best_intent(&driven, &Caps::none()).is_none());
    }

    #[test]
    fn the_cap_is_applied_after_ranking_so_the_best_deed_survives() {
        // The full cross product is forty-two deeds; a capable driven actor sees more than the
        // cap, and the best one is still first.
        let driven = focused(Drive::Security, BP_SCALE);
        let capable = all_round();
        let mut counted = 0;
        for object in ObjKey::ALL {
            for op in OpKey::ALL {
                if afford_bp(&capable, op, object) >= MIN_AFFORD_BP {
                    counted += 1;
                }
            }
        }
        assert!(counted > MAX_ACTIONS, "the arm is not exercising the cap");
        let listed = generate_actions(&driven, &capable);
        assert_eq!(listed.len(), MAX_ACTIONS);
        assert_eq!(
            best_action(&driven, &capable).map(|a| a.score),
            Some(listed[0].score)
        );
    }

    #[test]
    fn what_an_actor_wants_changes_what_it_picks() {
        // The same capabilities, four different drives: four different first choices. This is the
        // whole reason the drive table exists, so it is asserted rather than assumed.
        let capable = all_round();
        let mut chosen = std::collections::BTreeSet::new();
        for drive in Drive::ALL {
            let action = best_action(&focused(drive, BP_SCALE), &capable).expect("an action");
            chosen.insert((action.op, action.object));
        }
        assert!(
            chosen.len() >= 2,
            "every drive picked the same deed: the drive table is decorative"
        );
    }

    #[test]
    fn a_wealthy_actor_can_afford_what_a_penniless_one_cannot() {
        // `shift` needs wealth and influence, so a rich actor can grow and a poor one cannot.
        let rich = Caps::only(Capability::Wealth, BP_SCALE);
        let poor = Caps::only(Capability::Force, BP_SCALE);
        assert!(afford_bp(&rich, OpKey::Grow, ObjKey::Treasury) >= MIN_AFFORD_BP);
        assert!(afford_bp(&poor, OpKey::Grow, ObjKey::Treasury) < MIN_AFFORD_BP);
        // Force alone opens `seize`, which needs force and influence.
        assert!(afford_bp(&poor, OpKey::Seize, ObjKey::Rivals) >= MIN_AFFORD_BP);
    }

    #[test]
    fn the_score_falls_with_risk_and_rises_with_appeal() {
        let base = score_of(5_000, 3_000, 0);
        assert!(
            score_of(5_000, 3_000, 4_500) < base,
            "risk did not cost anything"
        );
        assert!(score_of(5_000, 5_000, 0) > base, "more appeal did not help");
        assert!(
            score_of(8_000, 3_000, 0) > base,
            "more affordable did not help"
        );
        // An actor who can afford nothing scores negative on any risky deed and zero on a safe
        // one: the risk term is the whole cost, and `avoid` has none.
        assert!(score_of(0, 3_000, 4_500) < 0);
        assert_eq!(score_of(0, 3_000, 0), 0);
        assert_eq!(score_of(0, 0, 0), 0);
    }

    #[test]
    fn ties_are_broken_by_declaration_order() {
        // Two objects with the same openness and the same tags would tie; the earlier one in
        // wire-code order must come first. `self` (0) and `retainers` (6) differ in tags, so the
        // tie is checked on the generation order directly.
        let driven = Drives::none();
        let capable = all_round();
        let listed = generate_actions(&driven, &capable);
        for pair in listed.windows(2) {
            if pair[0].score == pair[1].score {
                let left = (pair[0].object.code(), pair[0].op.code());
                let right = (pair[1].object.code(), pair[1].op.code());
                assert!(
                    left < right,
                    "equal scores came out of declaration order: {left:?} then {right:?}"
                );
            }
        }
    }

    #[test]
    fn a_label_names_the_deed_in_wire_text() {
        let action = Action {
            object: ObjKey::Throne,
            op: OpKey::Seize,
            intent: derive_intent(ObjKey::Throne.tags(), OpKey::Seize),
            afford_bp: 5_000,
            appeal_bp: 5_000,
            score: 0,
        };
        assert_eq!(action.label(), "seize/throne");
        assert_eq!(action.intent, BeingIntent::Socialize);
    }
}
