//! Batch-2 acceptance tests for `agent-runtime::skill` (contract `JOB-0011` §8.5 proof 8, and the
//! purity/unknown-tool halves of proof 9).
//!
//! `SkillRegistry` is a validated, ordered store of canned plans; `plan_from_skill` is the pure
//! expansion that puts a skill through the same [`accept_plan`] gate as any other plan. Nothing
//! here grants authority: a skill can only name tools, and a name is not a permission.

mod common;

use agent_runtime::{
    MAX_PLAN_STEPS, MAX_SKILL_DESCRIPTION_BYTES, Plan, PlanError, PlanStep, SkillError,
    SkillRegistry, SkillSpec, plan_from_skill,
};

fn spec(name: &str) -> SkillSpec {
    SkillSpec {
        name: name.to_owned(),
        description: format!("the {name} skill"),
        steps: vec![PlanStep::new("echo", common::ECHO_INPUT)],
    }
}

/// Proof 8, variant 1: two specs may not share a name.
#[test]
fn a_duplicate_skill_name_is_refused() {
    let error = SkillRegistry::new(vec![spec("greet"), spec("greet")])
        .expect_err("the second `greet` must be refused");

    assert_eq!(
        error,
        SkillError::DuplicateName {
            name: "greet".to_owned(),
        }
    );
}

/// Proof 8, variant 2: a name that is empty — or only whitespace — is refused.
#[test]
fn an_empty_skill_name_is_refused() {
    assert_eq!(
        SkillRegistry::new(vec![spec("")]).expect_err("empty names are refused"),
        SkillError::EmptyName
    );
    assert_eq!(
        SkillRegistry::new(vec![spec("   ")]).expect_err("blank names are refused too"),
        SkillError::EmptyName
    );
}

/// Proof 8, variant 3: a skill with no steps would expand to an empty plan, so it is refused at
/// registration rather than later.
#[test]
fn a_skill_with_no_steps_is_refused() {
    let mut empty = spec("empty");
    empty.steps.clear();

    let error = SkillRegistry::new(vec![empty]).expect_err("an empty skill is refused");

    assert_eq!(
        error,
        SkillError::EmptySteps {
            name: "empty".to_owned(),
        }
    );
}

/// Proof 8, variant 4: a skill may not carry more steps than a plan may.
#[test]
fn a_skill_over_the_step_limit_is_refused() {
    let mut long = spec("long");
    long.steps = (0..=MAX_PLAN_STEPS)
        .map(|_| PlanStep::new("echo", common::ECHO_INPUT))
        .collect();

    let error = SkillRegistry::new(vec![long]).expect_err("nine steps is nine too many");

    assert_eq!(
        error,
        SkillError::TooManySteps {
            name: "long".to_owned(),
            count: MAX_PLAN_STEPS + 1,
            max: MAX_PLAN_STEPS,
        }
    );
}

/// Proof 8, variant 5: the description has a byte ceiling — and the ceiling itself is allowed.
#[test]
fn a_skill_description_over_the_byte_limit_is_refused() {
    let mut at_limit = spec("at_limit");
    at_limit.description = "d".repeat(MAX_SKILL_DESCRIPTION_BYTES);
    let registry = SkillRegistry::new(vec![at_limit]).expect("the limit itself is allowed");
    assert_eq!(registry.len(), 1);

    let mut over = spec("over");
    over.description = "d".repeat(MAX_SKILL_DESCRIPTION_BYTES + 1);
    let error = SkillRegistry::new(vec![over]).expect_err("one byte over is over");

    assert_eq!(
        error,
        SkillError::DescriptionTooLong {
            name: "over".to_owned(),
            bytes: MAX_SKILL_DESCRIPTION_BYTES + 1,
            max: MAX_SKILL_DESCRIPTION_BYTES,
        }
    );
}

/// The first failure in input order wins, and within one spec the checks run in the documented
/// order (name before duplicate before steps before description).
#[test]
fn the_first_skill_failure_in_input_order_is_reported() {
    // A bad first spec hides the duplicate that follows it.
    let error = SkillRegistry::new(vec![spec(""), spec("greet"), spec("greet")])
        .expect_err("the first bad spec is the one reported");
    assert_eq!(error, SkillError::EmptyName);

    // Within a single spec, `EmptySteps` is reported before `DescriptionTooLong`.
    let mut both = spec("both");
    both.steps.clear();
    both.description = "d".repeat(MAX_SKILL_DESCRIPTION_BYTES + 1);
    assert_eq!(
        SkillRegistry::new(vec![both]).expect_err("two faults, one report"),
        SkillError::EmptySteps {
            name: "both".to_owned()
        }
    );
}

/// Registration is order-independent in *lookup* and deterministic in *listing*: names come back
/// sorted because the store is a `BTreeMap`, never in hash order.
#[test]
fn names_are_sorted_and_lookup_is_exact() {
    let registry = SkillRegistry::new(vec![spec("zeta"), spec("alpha"), spec("mid")])
        .expect("three valid skills");

    assert_eq!(registry.names(), vec!["alpha", "mid", "zeta"]);
    assert_eq!(registry.len(), 3);
    assert!(!registry.is_empty());
    assert_eq!(registry.get("mid").map(|s| s.name.as_str()), Some("mid"));
    assert!(registry.get("Mid").is_none(), "lookup is exact, not fuzzy");
    assert!(
        SkillRegistry::new(Vec::new())
            .expect("an empty registry is valid")
            .is_empty()
    );
}

/// Proof 9, first half: expansion is a pure function — same inputs, field-equal output — and it
/// preserves the skill's step order and inputs exactly.
#[test]
fn plan_from_skill_is_pure_and_preserves_the_steps() {
    let tools = common::registry();
    let skill = SkillSpec {
        name: "two_steps".to_owned(),
        description: "echo twice".to_owned(),
        steps: vec![
            PlanStep::new("echo", r#"{"note":"first"}"#),
            PlanStep::new("echo", r#"{"note":"second"}"#),
        ],
    };

    let first = plan_from_skill(&tools, &skill).expect("both steps name a registered tool");
    let second = plan_from_skill(&tools, &skill).expect("a second call must agree");

    assert_eq!(first, second, "expansion must be a pure function");
    assert_eq!(
        first.steps, skill.steps,
        "step order and inputs are preserved"
    );
    assert!(
        first.rationale.contains("two_steps") && first.rationale.contains('2'),
        "the rationale names the skill and its step count: {}",
        first.rationale
    );
    assert_eq!(
        first,
        Plan {
            steps: skill.steps.clone(),
            rationale: first.rationale.clone(),
        }
    );
}

/// Proof 9, second half: a skill naming an unregistered tool is refused when it is expanded.
#[test]
fn plan_from_skill_refuses_an_unknown_tool() {
    let tools = common::registry();
    let skill = SkillSpec {
        name: "wishful".to_owned(),
        description: "names a tool that does not exist".to_owned(),
        steps: vec![PlanStep::new("not_a_tool", "{}")],
    };

    let error = plan_from_skill(&tools, &skill).expect_err("a skill cannot invent tools");

    assert_eq!(
        error,
        PlanError::UnknownTool {
            tool: "not_a_tool".to_owned(),
        }
    );
}

/// A hand-built `SkillSpec` (one that skipped registration) still cannot produce an empty plan.
#[test]
fn plan_from_skill_refuses_a_hand_built_empty_skill() {
    let tools = common::registry();
    let skill = SkillSpec {
        name: "sneaky".to_owned(),
        description: "built without the registry".to_owned(),
        steps: Vec::new(),
    };

    assert_eq!(
        plan_from_skill(&tools, &skill).expect_err("no steps, no plan"),
        PlanError::Empty
    );
}
