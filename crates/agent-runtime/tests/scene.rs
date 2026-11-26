//! Integration tests for CAP-091 (`剧本/场景编辑`): the scene data model, its closed validation
//! gate, the deterministic executor and the capability gate.
//!
//! These tests only use what `agent-runtime` itself depends on (`serde_json`, `world-domain`), so
//! they add nothing to the crate's dependency set that `tests/dependency_freeze.rs` pins.

use std::collections::BTreeSet;

use agent_runtime::capability::{CapabilityGrant, CapabilitySet};
use agent_runtime::plugin::ManifestErrorCode;
use agent_runtime::scene::{
    FlagId, MAX_SCENE_CHOICES, MAX_SCENE_PARTICIPANTS, MAX_SCENE_PRECONDITIONS, MAX_SCENE_STEPS,
    MAX_SCENE_TEXT_BYTES, MAX_SCENE_WAIT_TICKS, MAX_SCENES, Scene, SceneAdvance, SceneChoice,
    SceneCondition, SceneEffect, SceneError, SceneErrorCode, SceneEvent, SceneFinishReason,
    SceneGate, SceneId, SceneInterrupt, SceneOutcome, SceneRuntime, SceneScript, SceneState,
    SceneStatus, SceneStep, SceneTool, accept_script, advance,
};
use world_domain::{EntityId, EntityKind, Tick};

// ---------------------------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------------------------

fn being(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Being, counter).expect("valid being id")
}

fn place(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Location, counter).expect("valid place id")
}

fn sid(raw: &str) -> SceneId {
    SceneId::new(raw).expect("valid scene id")
}

fn flag(raw: &str) -> FlagId {
    FlagId::new(raw).expect("valid flag id")
}

fn ending(outcome: SceneOutcome) -> SceneStep {
    SceneStep::End { outcome }
}

fn scene(id: &str, steps: Vec<SceneStep>) -> Scene {
    Scene {
        id: sid(id),
        title: "A scene".to_owned(),
        participants: vec![being(1)],
        location: None,
        preconditions: Vec::new(),
        steps,
    }
}

fn script(scenes: Vec<Scene>, start: &str) -> SceneScript {
    SceneScript {
        scenes,
        start: sid(start),
    }
}

/// A two-scene script that validates: `a` speaks, then branches into `b`.
fn speak_then_branch() -> SceneScript {
    let mut first = scene(
        "a",
        vec![
            SceneStep::Speak {
                speaker: being(1),
                line: "Hello there".to_owned(),
            },
            SceneStep::Branch {
                when: SceneCondition::Always,
                target: sid("b"),
            },
            ending(SceneOutcome::Success),
        ],
    );
    first.location = Some(place(2));
    script(
        vec![first, scene("b", vec![ending(SceneOutcome::Success)])],
        "a",
    )
}

// ---------------------------------------------------------------------------------------------
// 1. model and serialisation shape
// ---------------------------------------------------------------------------------------------

#[test]
fn a_script_round_trips_through_json_byte_for_byte() {
    let mut first = scene(
        "a",
        vec![
            SceneStep::Speak {
                speaker: being(1),
                line: "Hello there".to_owned(),
            },
            SceneStep::Act {
                actor: being(1),
                action: "waves".to_owned(),
            },
            SceneStep::Move {
                actor: being(1),
                to: place(3),
            },
            SceneStep::Wait { ticks: 2 },
            SceneStep::Branch {
                when: SceneCondition::FlagClear { flag: flag("done") },
                target: sid("b"),
            },
            SceneStep::Choice {
                prompt: "Pick a door".to_owned(),
                options: vec![SceneChoice {
                    label: "The left one".to_owned(),
                    target: sid("c"),
                    sets: vec![flag("done")],
                }],
            },
            SceneStep::Invoke {
                tool: SceneTool::SendMessage,
                purpose: "tell the player".to_owned(),
            },
            ending(SceneOutcome::Failure),
        ],
    );
    first.participants = vec![being(1), being(2)];
    first.location = Some(place(2));
    first.preconditions = vec![SceneCondition::Always];
    let script = script(
        vec![
            first,
            scene("b", vec![ending(SceneOutcome::Success)]),
            scene("c", vec![ending(SceneOutcome::Success)]),
        ],
        "a",
    );

    let once = serde_json::to_string(&script).expect("serialise");
    let twice = serde_json::to_string(&script).expect("serialise again");
    assert_eq!(once, twice, "serialisation is deterministic");
    let restored: SceneScript = serde_json::from_str(&once).expect("deserialise");
    assert_eq!(restored, script);
}

#[test]
fn a_bad_scene_id_cannot_be_deserialised() {
    let id: SceneId = serde_json::from_str("\"scene_1\"").expect("valid id");
    assert_eq!(id.as_str(), "scene_1");
    assert!(serde_json::from_str::<SceneId>("\"Bad Id\"").is_err());
    assert!(serde_json::from_str::<SceneId>("\"\"").is_err());
    assert!(serde_json::from_str::<FlagId>("\"Flag\"").is_err());
    assert!(serde_json::from_str::<FlagId>("\"flag_1\"").is_ok());
}

#[test]
fn flags_and_visited_serialise_in_sorted_order() {
    let state = SceneState {
        scene: sid("a"),
        step: 0,
        tick: Tick::ZERO,
        status: SceneStatus::Running,
        flags: BTreeSet::from([flag("zeta"), flag("alpha"), flag("mid")]),
        visited: BTreeSet::from([sid("z"), sid("a")]),
    };
    let json = serde_json::to_string(&state).expect("serialise");
    let alpha = json.find("alpha").expect("alpha present");
    let mid = json.find("mid").expect("mid present");
    let zeta = json.find("zeta").expect("zeta present");
    assert!(alpha < mid && mid < zeta, "flags are sorted: {json}");
    let first = json.find("\"a\"").expect("a present");
    let last = json.find("\"z\"").expect("z present");
    assert!(first < last, "visited is sorted: {json}");
}

// ---------------------------------------------------------------------------------------------
// 2. the validation gate: one table, two readouts
// ---------------------------------------------------------------------------------------------

/// Every script that must be refused, and the code it must be refused with.
///
/// The table is deliberately written as data so that one test can assert the *code* of each case
/// and another can assert that the 32-code set has no unreachable member.
fn refused_scripts() -> Vec<(&'static str, SceneScript, SceneErrorCode)> {
    let mut cases: Vec<(&'static str, SceneScript, SceneErrorCode)> = Vec::new();

    cases.push((
        "empty script",
        script(Vec::new(), "a"),
        SceneErrorCode::EmptyScript,
    ));

    let crowded: Vec<Scene> = (0..=MAX_SCENES)
        .map(|index| scene(&format!("s{index}"), vec![ending(SceneOutcome::Success)]))
        .collect();
    cases.push((
        "too many scenes",
        script(crowded, "s0"),
        SceneErrorCode::TooManyScenes,
    ));

    cases.push((
        "duplicate scene",
        script(
            vec![
                scene("a", vec![ending(SceneOutcome::Success)]),
                scene("a", vec![ending(SceneOutcome::Success)]),
            ],
            "a",
        ),
        SceneErrorCode::DuplicateScene,
    ));

    cases.push((
        "unknown start scene",
        script(vec![scene("a", vec![ending(SceneOutcome::Success)])], "b"),
        SceneErrorCode::UnknownStartScene,
    ));

    cases.push((
        "scene without steps",
        script(vec![scene("a", Vec::new())], "a"),
        SceneErrorCode::EmptyScene,
    ));

    let mut crowded_steps: Vec<SceneStep> = (0..MAX_SCENE_STEPS)
        .map(|_| SceneStep::Wait { ticks: 1 })
        .collect();
    crowded_steps.push(ending(SceneOutcome::Success));
    cases.push((
        "too many steps",
        script(vec![scene("a", crowded_steps)], "a"),
        SceneErrorCode::TooManySteps,
    ));

    cases.push((
        "scene without an ending",
        script(
            vec![scene(
                "a",
                vec![SceneStep::Speak {
                    speaker: being(1),
                    line: "no ending".to_owned(),
                }],
            )],
            "a",
        ),
        SceneErrorCode::MissingEnding,
    ));

    cases.push((
        "ending before the last step",
        script(
            vec![scene(
                "a",
                vec![ending(SceneOutcome::Success), SceneStep::Wait { ticks: 1 }],
            )],
            "a",
        ),
        SceneErrorCode::MisplacedEnding,
    ));

    cases.push((
        "authored interruption",
        script(
            vec![scene("a", vec![ending(SceneOutcome::Interrupted)])],
            "a",
        ),
        SceneErrorCode::AuthoredInterruption,
    ));

    cases.push((
        "blank line",
        script(
            vec![scene(
                "a",
                vec![
                    SceneStep::Speak {
                        speaker: being(1),
                        line: "   ".to_owned(),
                    },
                    ending(SceneOutcome::Success),
                ],
            )],
            "a",
        ),
        SceneErrorCode::EmptyText,
    ));

    cases.push((
        "oversized line",
        script(
            vec![scene(
                "a",
                vec![
                    SceneStep::Speak {
                        speaker: being(1),
                        line: "a".repeat(MAX_SCENE_TEXT_BYTES + 1),
                    },
                    ending(SceneOutcome::Success),
                ],
            )],
            "a",
        ),
        SceneErrorCode::FieldTooLong,
    ));

    cases.push((
        "control character in a line",
        script(
            vec![scene(
                "a",
                vec![
                    SceneStep::Speak {
                        speaker: being(1),
                        line: "a\u{7}b".to_owned(),
                    },
                    ending(SceneOutcome::Success),
                ],
            )],
            "a",
        ),
        SceneErrorCode::ControlCharacter,
    ));

    cases.push((
        "active markup in a line",
        script(
            vec![scene(
                "a",
                vec![
                    SceneStep::Speak {
                        speaker: being(1),
                        line: "<script>alert(1)</script>".to_owned(),
                    },
                    ending(SceneOutcome::Success),
                ],
            )],
            "a",
        ),
        SceneErrorCode::ForbiddenMarkup,
    ));

    cases.push((
        "too many participants",
        script(
            vec![Scene {
                id: sid("a"),
                title: "Crowded".to_owned(),
                participants: (1..=MAX_SCENE_PARTICIPANTS as u128 + 1)
                    .map(being)
                    .collect(),
                location: None,
                preconditions: Vec::new(),
                steps: vec![ending(SceneOutcome::Success)],
            }],
            "a",
        ),
        SceneErrorCode::TooManyParticipants,
    ));

    cases.push((
        "duplicate participant",
        script(
            vec![Scene {
                id: sid("a"),
                title: "Twice".to_owned(),
                participants: vec![being(1), being(1)],
                location: None,
                preconditions: Vec::new(),
                steps: vec![ending(SceneOutcome::Success)],
            }],
            "a",
        ),
        SceneErrorCode::DuplicateParticipant,
    ));

    cases.push((
        "participant is not a being",
        script(
            vec![Scene {
                id: sid("a"),
                title: "Impostor".to_owned(),
                participants: vec![place(9)],
                location: None,
                preconditions: Vec::new(),
                steps: vec![ending(SceneOutcome::Success)],
            }],
            "a",
        ),
        SceneErrorCode::ParticipantNotBeing,
    ));

    cases.push((
        "speaker is not a participant",
        script(
            vec![scene(
                "a",
                vec![
                    SceneStep::Speak {
                        speaker: being(2),
                        line: "I am here".to_owned(),
                    },
                    ending(SceneOutcome::Success),
                ],
            )],
            "a",
        ),
        SceneErrorCode::UnknownParticipant,
    ));

    cases.push((
        "location is not a place",
        script(
            vec![Scene {
                id: sid("a"),
                title: "Nowhere".to_owned(),
                participants: vec![being(1)],
                location: Some(being(5)),
                preconditions: Vec::new(),
                steps: vec![ending(SceneOutcome::Success)],
            }],
            "a",
        ),
        SceneErrorCode::InvalidLocation,
    ));

    cases.push((
        "move target is not a place",
        script(
            vec![scene(
                "a",
                vec![
                    SceneStep::Move {
                        actor: being(1),
                        to: being(2),
                    },
                    ending(SceneOutcome::Success),
                ],
            )],
            "a",
        ),
        SceneErrorCode::MoveTargetNotLocation,
    ));

    cases.push((
        "too many preconditions",
        script(
            vec![Scene {
                id: sid("a"),
                title: "Demanding".to_owned(),
                participants: vec![being(1)],
                location: None,
                preconditions: (0..=MAX_SCENE_PRECONDITIONS)
                    .map(|_| SceneCondition::Always)
                    .collect(),
                steps: vec![ending(SceneOutcome::Success)],
            }],
            "a",
        ),
        SceneErrorCode::TooManyConditions,
    ));

    cases.push((
        "too many choice options",
        script(
            vec![scene(
                "a",
                vec![SceneStep::Choice {
                    prompt: "Pick".to_owned(),
                    options: (0..=MAX_SCENE_CHOICES)
                        .map(|_| SceneChoice {
                            label: "An option".to_owned(),
                            target: sid("a"),
                            sets: Vec::new(),
                        })
                        .collect(),
                }],
            )],
            "a",
        ),
        SceneErrorCode::TooManyChoices,
    ));

    cases.push((
        "choice without options",
        script(
            vec![scene(
                "a",
                vec![
                    SceneStep::Choice {
                        prompt: "Pick".to_owned(),
                        options: Vec::new(),
                    },
                    ending(SceneOutcome::Success),
                ],
            )],
            "a",
        ),
        SceneErrorCode::EmptyChoice,
    ));

    cases.push((
        "wait of zero ticks",
        script(
            vec![scene(
                "a",
                vec![SceneStep::Wait { ticks: 0 }, ending(SceneOutcome::Success)],
            )],
            "a",
        ),
        SceneErrorCode::InvalidWait,
    ));

    cases.push((
        "wait beyond the limit",
        script(
            vec![scene(
                "a",
                vec![
                    SceneStep::Wait {
                        ticks: MAX_SCENE_WAIT_TICKS + 1,
                    },
                    ending(SceneOutcome::Success),
                ],
            )],
            "a",
        ),
        SceneErrorCode::InvalidWait,
    ));

    cases.push((
        "branch to a scene that does not exist",
        script(
            vec![scene(
                "a",
                vec![
                    SceneStep::Branch {
                        when: SceneCondition::Always,
                        target: sid("nowhere"),
                    },
                    ending(SceneOutcome::Success),
                ],
            )],
            "a",
        ),
        SceneErrorCode::UnknownJumpTarget,
    ));

    cases.push((
        "choice to a scene that does not exist",
        script(
            vec![scene(
                "a",
                vec![
                    SceneStep::Choice {
                        prompt: "Pick".to_owned(),
                        options: vec![SceneChoice {
                            label: "Into the void".to_owned(),
                            target: sid("nowhere"),
                            sets: Vec::new(),
                        }],
                    },
                    ending(SceneOutcome::Success),
                ],
            )],
            "a",
        ),
        SceneErrorCode::UnknownJumpTarget,
    ));

    cases.push((
        "condition naming a scene that does not exist",
        script(
            vec![scene(
                "a",
                vec![
                    SceneStep::Branch {
                        when: SceneCondition::NotVisited {
                            scene: sid("nowhere"),
                        },
                        target: sid("a"),
                    },
                    ending(SceneOutcome::Success),
                ],
            )],
            "a",
        ),
        SceneErrorCode::UnknownJumpTarget,
    ));

    cases.push((
        "two scenes jumping to each other",
        script(
            vec![
                scene(
                    "a",
                    vec![
                        SceneStep::Branch {
                            when: SceneCondition::Always,
                            target: sid("b"),
                        },
                        ending(SceneOutcome::Success),
                    ],
                ),
                scene(
                    "b",
                    vec![
                        SceneStep::Branch {
                            when: SceneCondition::Always,
                            target: sid("a"),
                        },
                        ending(SceneOutcome::Success),
                    ],
                ),
            ],
            "a",
        ),
        SceneErrorCode::CyclicScript,
    ));

    cases.push((
        "a scene jumping to itself",
        script(
            vec![scene(
                "a",
                vec![
                    SceneStep::Branch {
                        when: SceneCondition::Always,
                        target: sid("a"),
                    },
                    ending(SceneOutcome::Success),
                ],
            )],
            "a",
        ),
        SceneErrorCode::CyclicScript,
    ));

    cases
}

#[test]
fn validation_reports_the_documented_code() {
    for (name, candidate, expected) in refused_scripts() {
        let error = accept_script(&candidate).expect_err(name);
        assert_eq!(error.code(), expected, "{name}: {error}");
    }
}

#[test]
fn every_error_code_is_reachable() {
    let mut seen: BTreeSet<SceneErrorCode> = BTreeSet::new();

    // InvalidId can only come from the newtype: a script cannot even hold a bad id.
    seen.insert(SceneId::new("bad id").expect_err("invalid id").code());

    for (name, candidate, expected) in refused_scripts() {
        let error = accept_script(&candidate).expect_err(name);
        seen.insert(error.code());
        assert_eq!(error.code(), expected, "{name}: {error}");
    }

    // Runtime codes.
    let valid = speak_then_branch();
    let start = SceneState::start(&valid).expect("start");

    let unknown_scene = SceneState {
        scene: sid("ghost"),
        step: 0,
        tick: Tick::ZERO,
        status: SceneStatus::Running,
        flags: BTreeSet::new(),
        visited: BTreeSet::new(),
    };
    seen.insert(
        advance(&valid, &unknown_scene, SceneEvent::Advance)
            .expect_err("unknown scene")
            .code(),
    );

    let overflowing = SceneState {
        tick: Tick::MAX,
        ..start.clone()
    };
    seen.insert(
        advance(&valid, &overflowing, SceneEvent::Advance)
            .expect_err("tick overflow")
            .code(),
    );

    let choice_script = script(
        vec![
            scene(
                "a",
                vec![
                    SceneStep::Choice {
                        prompt: "Pick".to_owned(),
                        options: vec![SceneChoice {
                            label: "Go".to_owned(),
                            target: sid("b"),
                            sets: Vec::new(),
                        }],
                    },
                    ending(SceneOutcome::Success),
                ],
            ),
            scene("b", vec![ending(SceneOutcome::Success)]),
        ],
        "a",
    );
    let choice_start = SceneState::start(&choice_script).expect("start");
    seen.insert(
        advance(&choice_script, &choice_start, SceneEvent::Advance)
            .expect_err("advance on a choice")
            .code(),
    );

    let finished = SceneState {
        status: SceneStatus::Finished {
            outcome: SceneOutcome::Success,
            reason: SceneFinishReason::Authored,
        },
        ..start.clone()
    };
    seen.insert(
        advance(&valid, &finished, SceneEvent::Advance)
            .expect_err("finished scene")
            .code(),
    );

    let guarded = script(
        vec![Scene {
            id: sid("a"),
            title: "Guarded".to_owned(),
            participants: vec![being(1)],
            location: None,
            preconditions: vec![SceneCondition::FlagSet { flag: flag("open") }],
            steps: vec![ending(SceneOutcome::Success)],
        }],
        "a",
    );
    seen.insert(
        SceneState::start(&guarded)
            .expect_err("precondition unmet")
            .code(),
    );

    let mut gate = SceneGate::new(CapabilityGrant::deny_all());
    gate.declare(
        SceneTool::SendMessage,
        CapabilitySet::network(vec!["api.example.com".to_owned()]).expect("declaration"),
    );
    seen.insert(
        gate.admit(SceneTool::SendMessage, "session", Tick::ZERO)
            .expect_err("denied tool")
            .code(),
    );

    let all: BTreeSet<SceneErrorCode> = SceneErrorCode::ALL.into_iter().collect();
    assert_eq!(all.len(), 32, "the closed set holds 32 codes");
    assert_eq!(
        seen,
        all,
        "every code is reachable; missing {:?}",
        all.difference(&seen).collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------------------------------
// 3. the executor: one event, one step
// ---------------------------------------------------------------------------------------------

#[test]
fn a_speak_step_emits_its_line_and_advances_one_step_and_one_tick() {
    let script = script(
        vec![scene(
            "a",
            vec![
                SceneStep::Speak {
                    speaker: being(1),
                    line: "Hi".to_owned(),
                },
                SceneStep::Act {
                    actor: being(1),
                    action: "waves".to_owned(),
                },
                SceneStep::Move {
                    actor: being(1),
                    to: place(2),
                },
                SceneStep::Wait { ticks: 4 },
                ending(SceneOutcome::Success),
            ],
        )],
        "a",
    );
    let mut state = SceneState::start(&script).expect("start");

    let step = advance(&script, &state, SceneEvent::Advance).expect("speak");
    assert_eq!(
        step.effects,
        vec![SceneEffect::Speak {
            speaker: being(1),
            line: "Hi".to_owned(),
        }]
    );
    assert_eq!(step.state.step, 1);
    assert_eq!(step.state.tick, Tick::new(1));
    assert!(step.state.status.is_running());
    state = step.state;

    let step = advance(&script, &state, SceneEvent::Advance).expect("act");
    assert_eq!(
        step.effects,
        vec![SceneEffect::Act {
            actor: being(1),
            action: "waves".to_owned(),
        }]
    );
    assert_eq!(step.state.tick, Tick::new(2));
    state = step.state;

    let step = advance(&script, &state, SceneEvent::Advance).expect("move");
    assert_eq!(
        step.effects,
        vec![SceneEffect::Move {
            actor: being(1),
            to: place(2),
        }]
    );
    assert_eq!(step.state.tick, Tick::new(3));
    state = step.state;

    let step = advance(&script, &state, SceneEvent::Advance).expect("wait");
    assert_eq!(step.effects, vec![SceneEffect::Wait { ticks: 4 }]);
    assert_eq!(
        step.state.tick,
        Tick::new(7),
        "a wait advances by its length"
    );
    state = step.state;

    let step = advance(&script, &state, SceneEvent::Advance).expect("end");
    assert_eq!(
        step.effects,
        vec![SceneEffect::Finish {
            outcome: SceneOutcome::Success,
            reason: SceneFinishReason::Authored,
        }]
    );
    assert_eq!(step.state.outcome(), Some(SceneOutcome::Success));
}

#[test]
fn a_false_branch_falls_through_without_effects() {
    let script = script(
        vec![
            scene(
                "a",
                vec![
                    SceneStep::Branch {
                        when: SceneCondition::FlagSet {
                            flag: flag("never-set"),
                        },
                        target: sid("b"),
                    },
                    ending(SceneOutcome::Failure),
                ],
            ),
            scene("b", vec![ending(SceneOutcome::Success)]),
        ],
        "a",
    );
    let state = SceneState::start(&script).expect("start");
    let step = advance(&script, &state, SceneEvent::Advance).expect("branch");
    assert!(step.effects.is_empty(), "fall-through is not an effect");
    assert_eq!(step.state.scene, sid("a"));
    assert_eq!(step.state.step, 1);
    assert_eq!(step.state.tick, Tick::new(1));
}

#[test]
fn a_true_branch_is_a_jump_and_a_jump_is_one_step() {
    let script = speak_then_branch();
    let state = SceneState::start(&script).expect("start");
    let spoken = advance(&script, &state, SceneEvent::Advance).expect("speak");
    let jumped = advance(&script, &spoken.state, SceneEvent::Advance).expect("branch");

    assert_eq!(
        jumped.effects,
        vec![SceneEffect::Jump {
            from: sid("a"),
            to: sid("b"),
        }]
    );
    assert_eq!(jumped.state.scene, sid("b"));
    assert_eq!(
        jumped.state.step, 0,
        "the target's first step runs next call"
    );
    assert_eq!(jumped.state.tick, Tick::new(2));
    assert!(jumped.state.visited.contains(&sid("b")));
    assert!(jumped.state.visited.contains(&sid("a")));
}

#[test]
fn a_choice_pauses_and_choosing_sets_flags_before_jumping() {
    let script = script(
        vec![
            scene(
                "a",
                vec![
                    SceneStep::Choice {
                        prompt: "Which way?".to_owned(),
                        options: vec![
                            SceneChoice {
                                label: "Left".to_owned(),
                                target: sid("b"),
                                sets: vec![flag("left")],
                            },
                            SceneChoice {
                                label: "Right".to_owned(),
                                target: sid("b"),
                                sets: vec![flag("right")],
                            },
                        ],
                    },
                    ending(SceneOutcome::Success),
                ],
            ),
            scene("b", vec![ending(SceneOutcome::Success)]),
        ],
        "a",
    );
    let state = SceneState::start(&script).expect("start");

    let illegal = advance(&script, &state, SceneEvent::Advance).expect_err("choice needs a choice");
    assert_eq!(illegal.code(), SceneErrorCode::IllegalEvent);

    let out_of_range =
        advance(&script, &state, SceneEvent::Choose { option: 2 }).expect_err("out of range");
    assert_eq!(out_of_range.code(), SceneErrorCode::IllegalEvent);

    let chosen = advance(&script, &state, SceneEvent::Choose { option: 0 }).expect("choose");
    assert_eq!(
        chosen.effects,
        vec![SceneEffect::Jump {
            from: sid("a"),
            to: sid("b"),
        }]
    );
    assert!(chosen.state.flags.contains(&flag("left")));
    assert!(!chosen.state.flags.contains(&flag("right")));
    assert_eq!(chosen.state.scene, sid("b"));
}

#[test]
fn a_choice_on_a_step_that_takes_no_choice_is_an_illegal_event() {
    let script = speak_then_branch();
    let state = SceneState::start(&script).expect("start");
    let error = advance(&script, &state, SceneEvent::Choose { option: 0 })
        .expect_err("a speak step takes no choice");
    assert_eq!(error.code(), SceneErrorCode::IllegalEvent);
}

#[test]
fn an_interrupt_finishes_without_advancing_scene_time() {
    let script = speak_then_branch();
    let state = SceneState::start(&script).expect("start");
    let interrupted = advance(
        &script,
        &state,
        SceneEvent::Interrupt {
            reason: SceneInterrupt::ToolDenied,
        },
    )
    .expect("interrupt");
    assert_eq!(
        interrupted.effects,
        vec![SceneEffect::Finish {
            outcome: SceneOutcome::Interrupted,
            reason: SceneFinishReason::Interrupted(SceneInterrupt::ToolDenied),
        }]
    );
    assert_eq!(interrupted.state.tick, Tick::ZERO);
    assert_eq!(interrupted.state.step, 0);
    assert_eq!(interrupted.state.outcome(), Some(SceneOutcome::Interrupted));
}

#[test]
fn a_finished_scene_refuses_every_further_event() {
    let script = script(vec![scene("a", vec![ending(SceneOutcome::Failure)])], "a");
    let state = SceneState::start(&script).expect("start");
    let finished = advance(&script, &state, SceneEvent::Advance).expect("end");
    assert_eq!(finished.state.outcome(), Some(SceneOutcome::Failure));
    for event in [
        SceneEvent::Advance,
        SceneEvent::Choose { option: 0 },
        SceneEvent::Interrupt {
            reason: SceneInterrupt::Cancelled,
        },
    ] {
        let error = advance(&script, &finished.state, event).expect_err("finished");
        assert_eq!(error.code(), SceneErrorCode::Exhausted, "{event:?}");
    }
}

#[test]
fn a_jump_into_a_scene_whose_precondition_fails_is_refused() {
    let guarded = script(
        vec![
            scene(
                "a",
                vec![
                    SceneStep::Branch {
                        when: SceneCondition::Always,
                        target: sid("b"),
                    },
                    ending(SceneOutcome::Success),
                ],
            ),
            Scene {
                id: sid("b"),
                title: "Behind a door".to_owned(),
                participants: vec![being(1)],
                location: None,
                preconditions: vec![SceneCondition::FlagSet { flag: flag("open") }],
                steps: vec![ending(SceneOutcome::Success)],
            },
        ],
        "a",
    );
    let state = SceneState::start(&guarded).expect("start");
    let error = advance(&guarded, &state, SceneEvent::Advance).expect_err("closed door");
    assert_eq!(error.code(), SceneErrorCode::PreconditionUnsatisfied);

    // The same jump succeeds once the flag the precondition tests has been set.
    let mut open = state.clone();
    open.flags.insert(flag("open"));
    let jumped = advance(&guarded, &open, SceneEvent::Advance).expect("open door");
    assert_eq!(jumped.state.scene, sid("b"));
}

#[test]
fn a_state_pointing_past_the_last_step_is_refused_not_panicked() {
    let script = speak_then_branch();
    let state = SceneState::start(&script).expect("start");
    let past = SceneState {
        step: script.scene(&sid("a")).expect("scene").steps.len(),
        ..state
    };
    let error = advance(&script, &past, SceneEvent::Advance).expect_err("past the end");
    assert_eq!(error.code(), SceneErrorCode::Exhausted);
}

// ---------------------------------------------------------------------------------------------
// 4. determinism and re-entrancy
// ---------------------------------------------------------------------------------------------

#[test]
fn the_same_inputs_produce_the_same_advance_and_leave_the_input_untouched() {
    let script = speak_then_branch();
    let state = SceneState::start(&script).expect("start");
    let snapshot = state.clone();

    let first = advance(&script, &state, SceneEvent::Advance).expect("first");
    let second = advance(&script, &state, SceneEvent::Advance).expect("second");
    assert_eq!(first, second, "advance is a pure function");
    assert_eq!(state, snapshot, "advance does not mutate its input");
}

#[test]
fn a_whole_run_replays_to_the_same_effects() {
    fn run() -> Vec<SceneAdvance> {
        let script = speak_then_branch();
        let mut state = SceneState::start(&script).expect("start");
        let mut trail = Vec::new();
        for _ in 0..3 {
            let step = advance(&script, &state, SceneEvent::Advance).expect("step");
            state = step.state.clone();
            trail.push(step);
        }
        trail
    }
    assert_eq!(run(), run(), "a replay is identical, ticks included");
}

#[test]
fn a_state_survives_a_json_round_trip_and_continues_identically() {
    let script = speak_then_branch();
    let state = SceneState::start(&script).expect("start");
    let spoken = advance(&script, &state, SceneEvent::Advance).expect("speak");

    let json = serde_json::to_string(&spoken.state).expect("serialise");
    let restored: SceneState = serde_json::from_str(&json).expect("deserialise");
    assert_eq!(restored, spoken.state);

    let from_original = advance(&script, &spoken.state, SceneEvent::Advance).expect("original");
    let from_restored = advance(&script, &restored, SceneEvent::Advance).expect("restored");
    assert_eq!(from_original, from_restored);
}

// ---------------------------------------------------------------------------------------------
// 5. the capability gate: no side channel, no refusal without an audit event
// ---------------------------------------------------------------------------------------------

fn permitted_gate() -> SceneGate {
    let grant = CapabilityGrant::deny_all()
        .allow_host("api.example.com")
        .expect("network rule");
    let mut gate = SceneGate::new(grant);
    gate.declare(
        SceneTool::SendMessage,
        CapabilitySet::network(vec!["api.example.com".to_owned()]).expect("declaration"),
    );
    gate
}

fn denied_gate() -> SceneGate {
    let mut gate = SceneGate::new(CapabilityGrant::deny_all());
    gate.declare(
        SceneTool::SendMessage,
        CapabilitySet::network(vec!["api.example.com".to_owned()]).expect("declaration"),
    );
    gate
}

fn invoke_script() -> SceneScript {
    script(
        vec![scene(
            "a",
            vec![
                SceneStep::Invoke {
                    tool: SceneTool::SendMessage,
                    purpose: "tell the player".to_owned(),
                },
                ending(SceneOutcome::Success),
            ],
        )],
        "a",
    )
}

#[test]
fn a_permitted_tool_is_granted_and_audited() {
    let mut gate = permitted_gate();
    assert!(
        gate.admit(SceneTool::SendMessage, "session", Tick::new(1))
            .is_ok()
    );
    assert_eq!(gate.audit().len(), 1);
    assert_eq!(gate.audit().count_denied(), 0);
    assert!(gate.capabilities().declared("scene.send_message").is_some());
}

#[test]
fn a_denied_tool_uses_the_existing_deny_code_and_is_still_audited() {
    let mut gate = denied_gate();
    let fresh = gate.audit().hash();
    let error = gate
        .admit(SceneTool::SendMessage, "session", Tick::new(1))
        .expect_err("denied");
    assert_eq!(error.code(), SceneErrorCode::PermissionNotGranted);
    assert!(
        error.detail().starts_with("capability=network"),
        "the detail names the capability: {}",
        error.detail()
    );
    assert!(
        error.detail().contains("code=network_not_allowlisted"),
        "the detail reuses the existing deny code: {}",
        error.detail()
    );
    assert_eq!(gate.audit().len(), 1, "a refusal is an audited event");
    assert_eq!(gate.audit().count_denied(), 1);
    assert_ne!(
        gate.audit().hash(),
        fresh,
        "the denial is in the log's hash"
    );
}

#[test]
fn an_undeclared_tool_is_refused_without_inventing_an_audit_event() {
    let mut gate = SceneGate::new(CapabilityGrant::deny_all());
    let error = gate
        .admit(SceneTool::GenerateImage, "session", Tick::ZERO)
        .expect_err("undeclared");
    assert_eq!(error.code(), SceneErrorCode::PermissionNotGranted);
    assert!(
        error.detail().contains("undeclared"),
        "detail names the cause: {}",
        error.detail()
    );
    assert_eq!(
        gate.audit().len(),
        0,
        "nothing was adjudicated, so nothing is logged"
    );
}

#[test]
fn a_refused_invocation_does_not_advance_the_scene() {
    let script = invoke_script();
    let mut runtime = SceneRuntime::new(script, "session", denied_gate()).expect("runtime");
    let before = runtime.state().clone();
    let error = runtime
        .step(SceneEvent::Advance)
        .expect_err("the tool is refused");
    assert_eq!(error.code(), SceneErrorCode::PermissionNotGranted);
    assert_eq!(
        runtime.state(),
        &before,
        "a refused step leaves the state untouched"
    );
    assert_eq!(runtime.gate().audit().len(), 1, "but it is audited");
}

#[test]
fn a_granted_invocation_advances_and_reports_the_effect() {
    let script = invoke_script();
    let mut runtime = SceneRuntime::new(script, "session", permitted_gate()).expect("runtime");
    let effects = runtime.step(SceneEvent::Advance).expect("invoke");
    assert_eq!(
        effects,
        vec![SceneEffect::Invoke {
            tool: SceneTool::SendMessage,
            purpose: "tell the player".to_owned(),
        }]
    );
    assert_eq!(runtime.state().step, 1);
    assert_eq!(runtime.gate().audit().len(), 1);
    assert_eq!(runtime.gate().audit().count_denied(), 0);
}

#[test]
fn a_runtime_refuses_a_script_that_the_gate_would_refuse() {
    let broken = script(vec![scene("a", Vec::new())], "a");
    let error = SceneRuntime::new(
        broken,
        "session",
        SceneGate::new(CapabilityGrant::deny_all()),
    )
    .expect_err("empty scene");
    assert_eq!(error.code(), SceneErrorCode::EmptyScene);
}

// ---------------------------------------------------------------------------------------------
// 6. error reporting
// ---------------------------------------------------------------------------------------------

#[test]
fn a_permission_failure_reuses_the_manifest_code_and_others_do_not() {
    let denied = SceneError::permission("capability=network code=network_not_allowlisted");
    assert_eq!(denied.code(), SceneErrorCode::PermissionNotGranted);
    assert_eq!(
        denied.manifest_code(),
        Some(ManifestErrorCode::PermissionNotGranted)
    );
    let shape = SceneError::new(SceneErrorCode::EmptyScript, "no scenes");
    assert_eq!(shape.manifest_code(), None);
}

#[test]
fn an_error_detail_is_bounded_and_keeps_valid_utf8() {
    let detail = "错".repeat(SceneError::MAX_DETAIL_BYTES);
    let error = SceneError::new(SceneErrorCode::FieldTooLong, detail);
    assert!(error.detail().len() <= SceneError::MAX_DETAIL_BYTES);
    assert!(error.detail().ends_with('…'));
    assert_eq!(
        error.to_string(),
        format!("scene_field_too_long: {}", error.detail())
    );
}

#[test]
fn every_spelling_is_prefixed_and_distinct() {
    let mut names: Vec<&'static str> = SceneErrorCode::ALL
        .iter()
        .map(|code| code.as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 32);
    assert!(names.iter().all(|name| name.starts_with("scene_")));
    assert_eq!(SceneErrorCode::ALL.len(), 32);
}
