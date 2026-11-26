//! The agent field's promises, checked against the old engine's own table (CAP-058).
//!
//! [`world_sim::agentfield`] is a pure layer: it takes an actor's drives and capabilities and
//! answers which of the kernel's five actions that actor would choose. Its unit tests pin the
//! tables entry by entry. This file pins the four claims that make it worth a whole CAP:
//!
//! * **the projection is total and landed in the kernel's vocabulary** — no (object, operation)
//!   pair can produce something `Mutation::SetBeingIntent` would refuse;
//! * **the capability gate is real** — an actor who lacks the primitive's capabilities considers
//!   nothing, and gets `None` rather than a fabricated fallback;
//! * **the drive table is load-bearing** — different drives, same capabilities, different choices;
//! * **the loss is bounded and named** — fifteen old intents become five, and every absorbed
//!   distinction is recoverable through `lost_intent`.
//!
//! It also checks the one thing a pure layer can be wrong about in a way unit tests cannot see:
//! whether the same inputs really do reach the same choice twice, which is the replay guarantee.

use std::collections::BTreeSet;

use world_domain::{BeingIntent, EntityId, EntityKind};

use world_sim::agentfield::{
    ACTION_BASELINE_BP, AffordTag, BP_SCALE, Capability, Caps, Drive, Drives, LostIntent,
    MAX_ACTIONS, MIN_AFFORD_BP, ObjKey, OpKey, PRODUCIBLE_INTENTS, Primitive, afford_bp,
    best_action, best_intent, derive_intent, generate_actions, lost_intent, old_intent, openness,
    score_of,
};

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

/// An actor with every capability maxed out.
fn all_round() -> Caps {
    Caps {
        values: [BP_SCALE; Capability::COUNT],
    }
}

/// The old engine's `viewOfClan`, at rest: a house with power, some wealth and some authority.
fn clan_like() -> (Drives, Caps) {
    let drives = Drives {
        weights: [6_000, 4_000, 3_000, 2_000, 1_000, 3_000],
    };
    let caps = Caps {
        values: [5_000, 5_000, 5_000, 3_000, 4_000, 5_000],
    };
    (drives, caps)
}

#[test]
fn no_pair_of_object_and_operation_can_escape_the_kernel_vocabulary() {
    // Forty-two pairs; every one lands on a kernel intent, and no intent is unreachable.
    let mut reached: BTreeSet<BeingIntent> = BTreeSet::new();
    for object in ObjKey::ALL {
        for op in OpKey::ALL {
            let intent = derive_intent(object.tags(), op);
            assert!(
                BeingIntent::ALL.contains(&intent),
                "{object:?} {op:?} produced {intent:?}, which the kernel does not know"
            );
            assert_eq!(
                BeingIntent::from_code(intent.code()),
                Some(intent),
                "the intent has no stable code"
            );
            reached.insert(intent);
        }
    }
    assert_eq!(reached.len(), BeingIntent::ALL.len());
    assert_eq!(PRODUCIBLE_INTENTS.len(), BeingIntent::ALL.len());
}

#[test]
fn an_actor_without_the_primitive_cannot_consider_the_deed() {
    // `transfer` (seize) needs force and influence; `link` (exchange) needs influence and wealth.
    let nobody = Caps::none();
    for op in OpKey::ALL {
        for object in ObjKey::ALL {
            assert_eq!(
                afford_bp(&nobody, op, object),
                0,
                "an actor who can do nothing was allowed to consider {op:?} on {object:?}"
            );
        }
    }
    assert!(generate_actions(&Drives::none(), &nobody).is_empty());
    // The fallback the old engine had (`{obj: self, op: hold, afford: 0.5}`) is deliberately
    // absent: an actor with no options answers `None`, and the caller decides what that means.
    assert!(best_action(&Drives::none(), &nobody).is_none());
    assert!(best_intent(&Drives::none(), &nobody).is_none());
}

#[test]
fn the_drive_table_decides_the_choice_while_the_capabilities_stay_fixed() {
    let caps = all_round();
    let mut by_drive: Vec<(Drive, Option<(ObjKey, OpKey)>)> = Vec::new();
    for drive in Drive::ALL {
        let action = best_action(&Drives::only(drive, BP_SCALE), &caps);
        by_drive.push((drive, action.map(|action| (action.object, action.op))));
    }
    let distinct: BTreeSet<_> = by_drive.iter().filter_map(|(_, choice)| *choice).collect();
    assert!(
        distinct.len() >= 3,
        "six drives produced only {} distinct choices: the drive table is nearly decorative",
        distinct.len()
    );
    // Security wants to hold or avoid; a security-only actor must never pick a seizure, which is
    // the risky deed the table prices at 45%.
    let (_, security) = by_drive
        .iter()
        .find(|(drive, _)| *drive == Drive::Security)
        .expect("security is a drive");
    if let Some((object, op)) = security {
        assert_ne!(
            *op,
            OpKey::Seize,
            "a security-only actor seized {object:?}: the risk term is not reaching the score"
        );
    }
}

#[test]
fn the_whole_old_vocabulary_is_kept_and_the_loss_is_named() {
    // Fifteen old intents, five kernel ones, and every old intent recoverable from its kernel
    // intent. Counted rather than described, so a later edit that keeps more (or fewer) of them
    // fails here and forces the documentation to move with it.
    let mut absorbed = 0usize;
    for intent in BeingIntent::ALL {
        let recovered = lost_intent(intent);
        assert!(
            !recovered.is_empty(),
            "{intent:?} claims to have absorbed nothing"
        );
        for old in &recovered {
            assert_eq!(old.kernel_intent(), intent);
        }
        absorbed += recovered.len();
    }
    assert_eq!(absorbed, LostIntent::COUNT);

    // `Move` is the thinnest rung: only the two defections reach it. If that ever changes, the
    // module documentation's table is wrong.
    assert_eq!(
        lost_intent(BeingIntent::Move),
        vec![LostIntent::Rebel, LostIntent::Defect]
    );
    assert_eq!(lost_intent(BeingIntent::Idle), vec![LostIntent::Loyal]);
    assert_eq!(
        lost_intent(BeingIntent::Rest),
        vec![LostIntent::Hedge, LostIntent::Fortify, LostIntent::Shelter]
    );
    assert_eq!(
        lost_intent(BeingIntent::Forage),
        vec![
            LostIntent::Amass,
            LostIntent::Seize,
            LostIntent::Hoard,
            LostIntent::Plunder
        ],
        "the list is in old-intent code order, not prose order"
    );
    assert_eq!(
        lost_intent(BeingIntent::Socialize),
        vec![
            LostIntent::Ally,
            LostIntent::Relief,
            LostIntent::Petition,
            LostIntent::Critique,
            LostIntent::Collude
        ]
    );
}

#[test]
fn the_same_actor_reaches_the_same_choice_twice() {
    // The replay guarantee, at the scale a single actor operates on: no rng, no clock, no float.
    let (drives, caps) = clan_like();
    let first = generate_actions(&drives, &caps);
    for _ in 0..8 {
        assert_eq!(generate_actions(&drives, &caps), first);
    }
    // And the order is total: two different actors' lists cannot tie in a way that depends on
    // anything but the declaration order of the closed sets.
    let (other_drives, other_caps) = clan_like();
    assert_eq!(
        best_action(&drives, &caps),
        best_action(&other_drives, &other_caps)
    );
}

#[test]
fn the_shortlist_is_capped_but_the_best_deed_is_never_hidden() {
    let (drives, caps) = clan_like();
    let shortlist = generate_actions(&drives, &caps);
    assert!(!shortlist.is_empty());
    assert!(shortlist.len() <= MAX_ACTIONS);
    // Every listed deed was affordable, and everything affordable was ranked before the cap.
    for action in &shortlist {
        assert!(action.afford_bp >= MIN_AFFORD_BP);
        assert_eq!(
            action.intent,
            derive_intent(action.object.tags(), action.op)
        );
    }
    // Ranking is descending.
    for pair in shortlist.windows(2) {
        assert!(pair[0].score >= pair[1].score);
    }
    assert_eq!(
        best_action(&drives, &caps).map(|action| action.score),
        Some(shortlist[0].score)
    );
}

#[test]
fn the_shortlist_is_the_best_eight_not_the_first_eight() {
    // The cap must be applied *after* ranking. It is not enough to assert that the list is
    // sorted: the generation order is object-major, so the first eight deeds come from `self`
    // and `throne`, while the eighth-best *by score* comes from an object further down the
    // table. Cutting before ranking therefore keeps the best deed but loses the tail of the
    // shortlist, which is exactly the mutation this arm exists to catch.
    let (drives, caps) = clan_like();
    let listed: Vec<(ObjKey, OpKey)> = generate_actions(&drives, &caps)
        .into_iter()
        .map(|action| (action.object, action.op))
        .collect();

    // Recompute the top eight independently of `generate_actions`' own ordering.
    let mut all: Vec<(i64, usize, ObjKey, OpKey)> = Vec::new();
    let mut position = 0usize;
    for object in ObjKey::ALL {
        for op in OpKey::ALL {
            let afford = afford_bp(&caps, op, object);
            if afford < MIN_AFFORD_BP {
                continue;
            }
            let score = score_of(afford, drives.appeal(op.serves()), op.risk_bp());
            all.push((score, position, object, op));
            position += 1;
        }
    }
    assert!(
        all.len() > MAX_ACTIONS,
        "the arm needs more affordable deeds than the cap: {}",
        all.len()
    );
    all.sort_by_key(|(score, position, _, _)| (std::cmp::Reverse(*score), *position));
    let expected: Vec<(ObjKey, OpKey)> = all
        .iter()
        .take(MAX_ACTIONS)
        .map(|(_, _, object, op)| (*object, *op))
        .collect();
    assert_eq!(
        listed, expected,
        "the shortlist is not the best {MAX_ACTIONS} deeds: the cap ran before the ranking"
    );
    // And the tail really is different from the generation-order prefix, or the arm proves
    // nothing: the first eight generated are `self`'s six and `throne`'s first two.
    let prefix: Vec<(ObjKey, OpKey)> = all
        .iter()
        .filter(|(_, position, _, _)| *position < 8)
        .map(|(_, _, object, op)| (*object, *op))
        .collect();
    assert_ne!(prefix, expected);
}

#[test]
fn every_deed_that_is_offered_is_one_the_actor_could_actually_carry_out() {
    // The two halves of the acceptance, in one arm: the deed must be affordable (this layer's
    // gate) and the intent must be a kernel intent (the world's gate). A deed that is only one of
    // the two is a bug of exactly the kind CAP-058 names.
    for drive in Drive::ALL {
        for cap in Capability::ALL {
            let drives = Drives::only(drive, BP_SCALE);
            let caps = Caps::only(cap, BP_SCALE);
            for action in generate_actions(&drives, &caps) {
                assert!(action.afford_bp >= MIN_AFFORD_BP);
                assert!(BeingIntent::ALL.contains(&action.intent));
                // The primitive's need list must actually include the capability that opened it.
                assert!(
                    action.op.primitive().need().contains(&cap),
                    "{:?} was offered to an actor whose only capability is {cap:?}",
                    action.op
                );
            }
        }
    }
}

#[test]
fn an_open_object_is_easier_to_act_on_than_a_closed_one() {
    // `self` is the most open object and the throne the least; the ordering is what makes the
    // openness table a table rather than a constant.
    let caps = all_round();
    let open_self = afford_bp(&caps, OpKey::Hold, ObjKey::SelfGround);
    let open_throne = afford_bp(&caps, OpKey::Hold, ObjKey::Throne);
    assert!(open_self > open_throne);
    assert_eq!(openness(ObjKey::SelfGround), 8_000);
    assert_eq!(openness(ObjKey::Throne), 4_000);
    // Every object has an openness the score can use, and none exceeds one whole.
    for object in ObjKey::ALL {
        let value = openness(object);
        assert!(
            value > 0 && value <= BP_SCALE,
            "{object:?} openness {value}"
        );
    }
}

#[test]
fn the_score_is_the_old_formula_multiplied_through() {
    // The old `aff * (appeal + 0.3) - (1 - aff) * risk * 0.5`, with every term in basis points.
    // Checked at the two extremes so the arithmetic cannot drift silently:
    let full = i64::from(BP_SCALE);
    // Total affordability, no risk: the whole appeal plus the baseline.
    assert_eq!(
        score_of(BP_SCALE, 5_000, 0),
        full * (i64::from(5_000) + i64::from(ACTION_BASELINE_BP))
    );
    // No affordability, maximum risk: only the risk term, and it is negative.
    assert!(score_of(0, 0, BP_SCALE) < 0);
    // A risk-free deed costs an unable actor nothing, which is why `avoid` is always available.
    assert_eq!(score_of(0, 0, 0), 0);
}

#[test]
fn the_primitive_table_covers_every_operation_the_vocabulary_names() {
    let mut reachable: BTreeSet<Primitive> = BTreeSet::new();
    for op in OpKey::ALL {
        reachable.insert(op.primitive());
    }
    // `read` has no operation in the old table — nothing in it was a pure look — and that is the
    // one hole this arm records rather than forbids.
    assert_eq!(reachable.len(), Primitive::ALL.len() - 1);
    assert!(!reachable.contains(&Primitive::Read));
    // Every tag is reachable from some object, or it is a distinction no choice can use.
    let mut tags: BTreeSet<AffordTag> = BTreeSet::new();
    for object in ObjKey::ALL {
        for tag in object.tags() {
            tags.insert(*tag);
        }
    }
    let unreachable: Vec<AffordTag> = AffordTag::ALL
        .into_iter()
        .filter(|tag| !tags.contains(tag))
        .collect();
    // The old engine had the same seven tags unreachable from `OBJECTS` alone: they exist for
    // `Thing`s (people, places, items) that the dynasty simulator built at runtime.
    assert!(unreachable.len() < AffordTag::COUNT);
    for tag in &unreachable {
        assert!(!objtag_is_covered(*tag), "{tag:?} is reachable after all");
    }
}

/// Whether a tag is covered by an object, used only to keep the list above honest.
fn objtag_is_covered(tag: AffordTag) -> bool {
    ObjKey::ALL
        .into_iter()
        .any(|object| object.tags().contains(&tag))
}

#[test]
fn the_old_intent_table_is_the_old_switch() {
    // One case per branch of the old `deriveEffect`, in the old order.
    assert_eq!(
        old_intent(ObjKey::Border.tags(), OpKey::Seize),
        LostIntent::Plunder
    );
    assert_eq!(
        old_intent(ObjKey::Throne.tags(), OpKey::Seize),
        LostIntent::Petition
    );
    assert_eq!(
        old_intent(ObjKey::People.tags(), OpKey::Seize),
        LostIntent::Rebel
    );
    assert_eq!(
        old_intent(ObjKey::Treasury.tags(), OpKey::Seize),
        LostIntent::Amass
    );
    assert_eq!(
        old_intent(ObjKey::Retainers.tags(), OpKey::Seize),
        LostIntent::Defect
    );
    assert_eq!(
        old_intent(ObjKey::SelfGround.tags(), OpKey::Seize),
        LostIntent::Seize
    );
    assert_eq!(
        old_intent(ObjKey::SelfGround.tags(), OpKey::Grow),
        LostIntent::Fortify
    );
    assert_eq!(
        old_intent(ObjKey::Treasury.tags(), OpKey::Hold),
        LostIntent::Hoard
    );
    assert_eq!(
        old_intent(ObjKey::People.tags(), OpKey::Hold),
        LostIntent::Shelter
    );
    assert_eq!(
        old_intent(ObjKey::Rivals.tags(), OpKey::Hold),
        LostIntent::Hedge
    );
    assert_eq!(
        old_intent(ObjKey::SelfGround.tags(), OpKey::Hold),
        LostIntent::Loyal
    );
    assert_eq!(
        old_intent(ObjKey::People.tags(), OpKey::Speak),
        LostIntent::Ally
    );
    assert_eq!(
        old_intent(ObjKey::Treasury.tags(), OpKey::Speak),
        LostIntent::Relief
    );
    assert_eq!(
        old_intent(ObjKey::Rivals.tags(), OpKey::Speak),
        LostIntent::Critique
    );
}

#[test]
fn a_being_identifier_is_the_only_thing_the_caller_has_to_supply() {
    // This layer reads no world at all: the actor is (drives, caps). The arm exists to keep it
    // that way — the moment a signature grows a `&WorldState`, this comment is the place to
    // explain why.
    let who = entity(EntityKind::Being, 7);
    let (drives, caps) = clan_like();
    let intent = best_intent(&drives, &caps).expect("an action");
    assert!(PRODUCIBLE_INTENTS.contains(&intent));
    // The identifier is not consulted, and the choice is identical for any other being.
    let other = entity(EntityKind::Being, 8);
    assert_eq!(intent, best_intent(&drives, &caps).expect("an action"));
    assert_ne!(who, other);
}
