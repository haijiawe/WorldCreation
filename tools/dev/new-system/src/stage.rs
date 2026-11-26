//! The fixed simulation stage vocabulary (docs/05-domain-runtime-contracts.md §4.2).
//!
//! Stage order is a compile-time fact, never a runtime choice: systems cannot add or reorder
//! stages at runtime. The tool therefore refuses an unknown stage loudly (exit 2) instead of
//! guessing, and stamps the chosen position into the generated file so a human reviewer can
//! see the ordering declaration instead of trusting a copy-paste.
//!
//! docs/05 §4.3 additionally fixes the commit order
//! `(stage, system_id, aggregate_kind, entity_id, mutation_sequence)`; the stage is the
//! leading key, which is why a wrong stage silently reorders commits.

use crate::error::ToolError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    ValidateInputs,
    DerivePhysical,
    Sense,
    DecideLocal,
    ApplyAcceptedProposals,
    ResolveDomains,
    CommitFacts,
    BuildProjections,
    SnapshotBoundary,
}

/// Lowest to highest. This array is the single authority for ordering inside the tool.
pub const ALL: [Stage; 9] = [
    Stage::ValidateInputs,
    Stage::DerivePhysical,
    Stage::Sense,
    Stage::DecideLocal,
    Stage::ApplyAcceptedProposals,
    Stage::ResolveDomains,
    Stage::CommitFacts,
    Stage::BuildProjections,
    Stage::SnapshotBoundary,
];

impl Stage {
    /// A plain "derive state from inputs" stage is the least surprising default for a new
    /// system; the generator prints the choice so a wrong default is visible in review.
    pub const DEFAULT: Stage = Stage::DerivePhysical;

    pub const fn as_str(self) -> &'static str {
        match self {
            Stage::ValidateInputs => "ValidateInputs",
            Stage::DerivePhysical => "DerivePhysical",
            Stage::Sense => "Sense",
            Stage::DecideLocal => "DecideLocal",
            Stage::ApplyAcceptedProposals => "ApplyAcceptedProposals",
            Stage::ResolveDomains => "ResolveDomains",
            Stage::CommitFacts => "CommitFacts",
            Stage::BuildProjections => "BuildProjections",
            Stage::SnapshotBoundary => "SnapshotBoundary",
        }
    }

    /// 1-based position in the fixed order.
    pub const fn ordinal(self) -> u8 {
        match self {
            Stage::ValidateInputs => 1,
            Stage::DerivePhysical => 2,
            Stage::Sense => 3,
            Stage::DecideLocal => 4,
            Stage::ApplyAcceptedProposals => 5,
            Stage::ResolveDomains => 6,
            Stage::CommitFacts => 7,
            Stage::BuildProjections => 8,
            Stage::SnapshotBoundary => 9,
        }
    }

    /// Accepts the canonical `PascalCase` spelling plus tolerant forms (`sense`,
    /// `derive_physical`, `Derive-Physical`) so aliases cannot silently turn into a new stage.
    pub fn parse(raw: &str) -> Result<Stage, ToolError> {
        let wanted = normalize(raw);
        if wanted.is_empty() {
            return Err(ToolError::usage(format!(
                "empty --stage; expected one of: {}",
                names()
            )));
        }
        for stage in ALL {
            if normalize(stage.as_str()) == wanted {
                return Ok(stage);
            }
        }
        Err(ToolError::usage(format!(
            "unknown stage {raw:?}; the stage vocabulary is fixed by docs/05 §4.2 and is, in \
             order: {}. Stage order is not a runtime choice.",
            names()
        )))
    }
}

/// `"ValidateInputs, DerivePhysical, ... Sense (3/9), ..."`.
pub fn names() -> String {
    let mut rendered = String::new();
    for stage in ALL {
        if !rendered.is_empty() {
            rendered.push_str(", ");
        }
        rendered.push_str(stage.as_str());
    }
    rendered
}

fn normalize(raw: &str) -> String {
    raw.chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .map(|character| character.to_ascii_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinals_are_dense_and_follow_the_documented_order() {
        for (index, stage) in ALL.iter().enumerate() {
            assert_eq!(
                stage.ordinal() as usize,
                index + 1,
                "{} is out of position",
                stage.as_str()
            );
        }
        assert_eq!(Stage::Sense.ordinal(), 3);
        assert_eq!(Stage::SnapshotBoundary.ordinal(), 9);
    }

    #[test]
    fn parse_accepts_canonical_and_tolerant_spellings() {
        assert_eq!(Stage::parse("Sense").unwrap(), Stage::Sense);
        assert_eq!(Stage::parse("sense").unwrap(), Stage::Sense);
        assert_eq!(
            Stage::parse("derive_physical").unwrap(),
            Stage::DerivePhysical
        );
        assert_eq!(
            Stage::parse("Apply-Accepted-Proposals").unwrap(),
            Stage::ApplyAcceptedProposals
        );
    }

    #[test]
    fn parse_rejects_unknown_stage_with_the_full_vocabulary() {
        let error = Stage::parse("Sensing").unwrap_err();
        assert_eq!(error.exit_code(), 2);
        for stage in ALL {
            assert!(
                error.message().contains(stage.as_str()),
                "{} should list every stage: {error}",
                stage.as_str()
            );
        }
    }

    #[test]
    fn parse_rejects_empty_stage() {
        assert_eq!(Stage::parse("   ").unwrap_err().exit_code(), 2);
    }

    #[test]
    fn default_stage_is_the_documented_default() {
        assert_eq!(Stage::DEFAULT, Stage::DerivePhysical);
    }
}
