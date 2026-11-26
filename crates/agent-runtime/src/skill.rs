//! Skills: named, pre-validated sequences of steps that expand into a [`Plan`].
//!
//! # Why a skill is data, not code
//!
//! A skill is a [`SkillSpec`]: a name, a description for a human, and a list of
//! [`PlanStep`]s. It is inert. Registering a skill does not register a tool, grant an ACL entry,
//! grant an approval or reserve budget; it only makes an ordered suggestion available by name.
//! Expanding a skill ([`plan_from_skill`]) produces a [`Plan`], and a plan still has to pass
//! [`accept_plan`] and then one dispatch gate per step — the same path a planner's output takes.
//!
//! # Where loading lives (not here)
//!
//! This crate is `io_free`: it has no file system and no network. Reading a skill file, parsing
//! it, and deciding which skills a world may offer all belong to `app-api`, which owns IO. What
//! arrives here is already parsed and is stored in memory only.
//!
//! # Determinism
//!
//! Specs are keyed by name in a [`BTreeMap`], so [`SkillRegistry::names`] is sorted and lookup is
//! independent of insertion order. Validation reports the *first* problem in the order the specs
//! were handed in, so the same input always fails the same way.

use std::collections::BTreeMap;

use crate::plan::{MAX_PLAN_STEPS, Plan, PlanError, PlanStep, accept_plan};
use crate::tool::{MAX_TOOL_DESCRIPTION_BYTES, ToolRegistry};

/// The largest skill description accepted, in bytes.
///
/// A skill description is shown to a human next to a tool description, in the same approval-like
/// prompt, so it takes the same ceiling rather than inventing a second one: 1 KiB of prose is
/// already far more than a chooser needs, and anything longer is a document, not a description.
pub const MAX_SKILL_DESCRIPTION_BYTES: usize = MAX_TOOL_DESCRIPTION_BYTES;

/// One skill: a name, a description for humans, and the steps it expands to.
///
/// The contract freezes these three fields (contract §8.2). The `name` is the identity used by
/// [`SkillRegistry`]; it is deliberately a `String` and not a `&'static str`, because skills are
/// loaded at run time by `app-api` and are not compiled into this crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillSpec {
    /// The skill's identity inside a registry. Must not be empty.
    pub name: String,
    /// One paragraph a chooser can show a human. Not interpreted.
    pub description: String,
    /// The steps this skill expands to; `1..=MAX_PLAN_STEPS`.
    pub steps: Vec<PlanStep>,
}

/// An in-memory set of skills, validated once at construction.
///
/// The private map is keyed by name, which is what makes [`Self::names`] sorted and makes
/// duplicate detection a single lookup rather than a scan. There is no mutator: a registry is
/// built from an already-validated list and then only read, so a skill cannot change its steps
/// between the moment it was checked and the moment it is expanded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRegistry {
    skills: BTreeMap<String, SkillSpec>,
}

impl SkillRegistry {
    /// Validate and build a registry from specs.
    ///
    /// Each spec is checked in the order it was handed in, and the first failure is returned. Per
    /// spec the order is: non-empty name, not a duplicate, at least one step, at most
    /// [`MAX_PLAN_STEPS`] steps, description within [`MAX_SKILL_DESCRIPTION_BYTES`]. Step tool
    /// names are **not** checked here: this function never receives a [`ToolRegistry`], and
    /// pretending to validate tool names without one would be worse than deferring to
    /// [`plan_from_skill`], which has both the skill and the registry.
    ///
    /// # Errors
    ///
    /// [`SkillError::EmptyName`], [`SkillError::DuplicateName`], [`SkillError::EmptySteps`],
    /// [`SkillError::TooManySteps`] or [`SkillError::DescriptionTooLong`].
    pub fn new(specs: Vec<SkillSpec>) -> Result<Self, SkillError> {
        let mut skills: BTreeMap<String, SkillSpec> = BTreeMap::new();
        for spec in specs {
            if spec.name.trim().is_empty() {
                return Err(SkillError::EmptyName);
            }
            if skills.contains_key(&spec.name) {
                return Err(SkillError::DuplicateName {
                    name: spec.name.clone(),
                });
            }
            if spec.steps.is_empty() {
                return Err(SkillError::EmptySteps {
                    name: spec.name.clone(),
                });
            }
            if spec.steps.len() > MAX_PLAN_STEPS {
                return Err(SkillError::TooManySteps {
                    name: spec.name.clone(),
                    count: spec.steps.len(),
                    max: MAX_PLAN_STEPS,
                });
            }
            if spec.description.len() > MAX_SKILL_DESCRIPTION_BYTES {
                return Err(SkillError::DescriptionTooLong {
                    name: spec.name.clone(),
                    bytes: spec.description.len(),
                    max: MAX_SKILL_DESCRIPTION_BYTES,
                });
            }
            skills.insert(spec.name.clone(), spec);
        }
        Ok(Self { skills })
    }

    /// Look a skill up by name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&SkillSpec> {
        self.skills.get(name)
    }

    /// Every skill name, sorted. Sorted because the map is ordered, not because this sorts.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.skills.keys().map(String::as_str).collect()
    }

    /// How many skills are registered.
    #[must_use]
    pub fn len(&self) -> usize {
        self.skills.len()
    }

    /// Whether no skill is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }
}

/// Why a skill was refused at registration.
///
/// Like [`PlanError`], every variant is a value: a bad skill file is a startup error the host
/// reports, not a panic that takes the application down.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SkillError {
    /// Two specs share a name. The first occurrence wins; the second is refused.
    #[error("duplicate skill name `{name}`")]
    DuplicateName {
        /// The name that appeared twice.
        name: String,
    },
    /// A spec's name is empty (or only whitespace).
    #[error("a skill has an empty name")]
    EmptyName,
    /// A spec has no steps, so expanding it would produce an empty plan.
    #[error("skill `{name}` has no steps")]
    EmptySteps {
        /// The offending skill's name.
        name: String,
    },
    /// A spec has more steps than [`MAX_PLAN_STEPS`].
    #[error("skill `{name}` has {count} steps, over the {max}-step limit")]
    TooManySteps {
        /// The offending skill's name.
        name: String,
        /// How many steps it declared.
        count: usize,
        /// The limit that was exceeded ([`MAX_PLAN_STEPS`]).
        max: usize,
    },
    /// A spec's description is larger than [`MAX_SKILL_DESCRIPTION_BYTES`].
    #[error("skill `{name}` description is {bytes} bytes, over the {max}-byte limit")]
    DescriptionTooLong {
        /// The offending skill's name.
        name: String,
        /// The description's length in bytes.
        bytes: usize,
        /// The limit that was exceeded ([`MAX_SKILL_DESCRIPTION_BYTES`]).
        max: usize,
    },
}

/// Expand a skill into a plan, through the same acceptance check a planner's output takes.
///
/// This is a pure function: the same `(skill, registry)` pair produces a field-equal [`Plan`]
/// every time, because nothing here reads a clock, a counter or a map's iteration order. The
/// rationale is derived from the skill's name and step count only.
///
/// # Errors
///
/// Whatever [`accept_plan`] reports — in particular [`PlanError::UnknownTool`] when the skill
/// names a tool that is not in `registry`, and [`PlanError::Empty`] for a skill with no steps (a
/// `SkillSpec` can be built by hand without going through [`SkillRegistry::new`]).
pub fn plan_from_skill(registry: &ToolRegistry, skill: &SkillSpec) -> Result<Plan, PlanError> {
    let plan = Plan {
        steps: skill.steps.clone(),
        rationale: format!(
            "expanded skill `{}` into {} step(s)",
            skill.name,
            skill.steps.len()
        ),
    };
    accept_plan(plan, registry)
}
