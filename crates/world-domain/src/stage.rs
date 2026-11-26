//! Scheduling vocabulary: stages, state lenses, cadence and system descriptors
//! (`docs/05-domain-runtime-contracts.md` §3, §4.1, §4.2).
//!
//! This module only *declares* systems. The `System` trait, change buffers and the
//! commit pipeline belong to the deterministic kernel (JOB-0004); nothing here runs.

use crate::{DomainError, SchemaVersion, SystemId, Tick};

closed_enum! {
    /// The fixed order in which systems run within one tick.
    ///
    /// The order is part of the deterministic contract: reordering it changes results,
    /// so variants are only ever appended, never reordered or renumbered.
    pub enum Stage {
        /// Validate and normalise incoming commands and accepted proposals.
        ValidateInputs = 0 => "ValidateInputs",
        /// Derive physical state (climate, geology, hydrology) from slow variables.
        DerivePhysical = 1 => "DerivePhysical",
        /// Sense the local situation for deciding agents.
        Sense = 2 => "Sense",
        /// Run local decisions that do not yet touch world facts.
        DecideLocal = 3 => "DecideLocal",
        /// Apply proposals that the arbiter already accepted.
        ApplyAcceptedProposals = 4 => "ApplyAcceptedProposals",
        /// Resolve domain interactions between aggregates.
        ResolveDomains = 5 => "ResolveDomains",
        /// Commit accepted mutations as world facts.
        CommitFacts = 6 => "CommitFacts",
        /// Build read models from committed facts.
        BuildProjections = 7 => "BuildProjections",
        /// Close the tick at a snapshot boundary.
        SnapshotBoundary = 8 => "SnapshotBoundary",
    }
}

closed_enum! {
    /// A coarse segment of world state (`docs/05` §3).
    ///
    /// Systems declare which lenses they read and write so the kernel can order them and
    /// a reviewer can see cross-domain coupling. Lenses are coarse on purpose: they are a
    /// scheduling and review tool, not a fine-grained borrow checker.
    pub enum StateLens {
        /// World metadata: identity, tick, revision, versions.
        Meta = 0 => "meta",
        /// Climate, terrain, geology, hydrology.
        Physical = 1 => "physical",
        /// Species, populations, biomass, habitats.
        Ecology = 2 => "ecology",
        /// Production, trade, prices, stocks.
        Economy = 3 => "economy",
        /// Beings, families, groups, culture.
        Society = 4 => "society",
        /// Settlement, infrastructure, technology.
        Civilization = 5 => "civilization",
        /// Factions, polities, diplomacy, conflict.
        Polity = 6 => "polity",
        /// Narratives, claims, memory, reputation.
        Narrative = 7 => "narrative",
        /// Per-system bookkeeping stored in the world state.
        SystemState = 8 => "system_state",
        /// Land, works, tools and the stock they hold — the material layer (JOB-0096).
        Material = 9 => "material",
    }
}

/// How often a system runs, expressed in ticks.
///
/// The kernel stores each system's `last_run_tick`; a system is due when
/// `now >= last_run_tick + interval`. The default is [`Cadence::EVERY_TICK`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cadence(u32);

impl Cadence {
    /// Run on every tick.
    pub const EVERY_TICK: Self = Self(1);

    /// Build a cadence from an interval in ticks.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::ZeroCadenceInterval`] for `0`: a zero interval has no
    /// meaning and would make scheduling depend on evaluation order.
    pub const fn every(ticks: u32) -> Result<Self, DomainError> {
        if ticks == 0 {
            return Err(DomainError::ZeroCadenceInterval);
        }
        Ok(Self(ticks))
    }

    /// The interval in ticks.
    pub const fn ticks(self) -> u32 {
        self.0
    }

    /// Whether a system that last ran at `last_run` is due at `now`.
    ///
    /// Uses saturating addition so a very large interval cannot wrap into "always due";
    /// a saturated sum simply never becomes due, which is the honest answer.
    pub const fn is_due(self, last_run: Tick, now: Tick) -> bool {
        now.get() >= last_run.get().saturating_add(self.0 as u64)
    }
}

impl Default for Cadence {
    fn default() -> Self {
        Self::EVERY_TICK
    }
}

impl serde::Serialize for Cadence {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u32(self.0)
    }
}

impl<'de> serde::Deserialize<'de> for Cadence {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let ticks = <u32 as serde::Deserialize<'de>>::deserialize(deserializer)?;
        Self::every(ticks).map_err(<D::Error as serde::de::Error>::custom)
    }
}

/// Declaration-only description of a simulation system.
///
/// This is the metadata half of a registered system: what it reads, what it writes, when
/// it runs and which schema version it speaks. The runnable half (the `System` trait) is
/// defined by the kernel job, so this crate stays free of behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct SystemMetaDescriptor {
    /// Stable system identifier, unique across the registry.
    pub id: SystemId,
    /// The pipeline stage this system runs in.
    pub stage: Stage,
    /// State lenses this system reads.
    pub reads: &'static [StateLens],
    /// State lenses this system writes.
    pub writes: &'static [StateLens],
    /// How often the system runs.
    pub cadence: Cadence,
    /// Schema version of the state this system owns.
    pub version: SchemaVersion,
    /// Whether the kernel may run this system concurrently with others of its stage.
    pub parallel_safe: bool,
}

impl SystemMetaDescriptor {
    /// Build a descriptor.
    pub const fn new(
        id: SystemId,
        stage: Stage,
        reads: &'static [StateLens],
        writes: &'static [StateLens],
        cadence: Cadence,
        version: SchemaVersion,
        parallel_safe: bool,
    ) -> Self {
        Self {
            id,
            stage,
            reads,
            writes,
            cadence,
            version,
            parallel_safe,
        }
    }

    /// Check the descriptor for self-contradiction.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::DuplicateLens`] when `reads` or `writes` lists the same lens
    /// twice. A lens appearing in both lists is allowed on purpose: a system may read and
    /// write the same segment (read-modify-write), and such a system must not be scheduled
    /// in parallel with another writer of that segment — the kernel enforces that from the
    /// two lists rather than from a duplicate declaration.
    pub fn validate(&self) -> Result<(), DomainError> {
        check_duplicate_lenses(self.reads, "reads")?;
        check_duplicate_lenses(self.writes, "writes")?;
        Ok(())
    }
}

fn check_duplicate_lenses(
    lenses: &'static [StateLens],
    list: &'static str,
) -> Result<(), DomainError> {
    for (index, lens) in lenses.iter().enumerate() {
        if lenses[..index].contains(lens) {
            return Err(DomainError::DuplicateLens { lens: *lens, list });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_LENSES: &[StateLens] = &[];

    #[test]
    fn stage_order_matches_the_documented_pipeline() {
        let expected = [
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
        assert_eq!(Stage::ALL, expected);
        assert_eq!(Stage::COUNT, 9);
        for (index, stage) in expected.iter().copied().enumerate() {
            assert_eq!(stage.code() as usize, index, "stage code drifted");
            assert_eq!(Stage::from_code(index as u8), Some(stage));
        }
        assert_eq!(Stage::ValidateInputs.as_str(), "ValidateInputs");
        assert_eq!(Stage::SnapshotBoundary.as_str(), "SnapshotBoundary");
        assert_eq!(Stage::from_text("DecideLocal"), Some(Stage::DecideLocal));
        assert_eq!(Stage::from_text("decide_local"), None);
        assert_eq!(Stage::from_code(9), None);
    }

    #[test]
    fn stages_compare_in_pipeline_order() {
        assert!(Stage::ValidateInputs < Stage::DerivePhysical);
        assert!(Stage::DerivePhysical < Stage::Sense);
        assert!(Stage::Sense < Stage::DecideLocal);
        assert!(Stage::DecideLocal < Stage::ApplyAcceptedProposals);
        assert!(Stage::ApplyAcceptedProposals < Stage::ResolveDomains);
        assert!(Stage::ResolveDomains < Stage::CommitFacts);
        assert!(Stage::CommitFacts < Stage::BuildProjections);
        assert!(Stage::BuildProjections < Stage::SnapshotBoundary);
        let mut stages = vec![Stage::SnapshotBoundary, Stage::Sense, Stage::CommitFacts];
        stages.sort();
        assert_eq!(
            stages,
            vec![Stage::Sense, Stage::CommitFacts, Stage::SnapshotBoundary]
        );
    }

    #[test]
    fn stage_uses_stable_text_and_codes() {
        assert_eq!(
            serde_json::to_string(&Stage::CommitFacts).expect("json"),
            "\"CommitFacts\""
        );
        assert!(serde_json::from_str::<Stage>("\"commit_facts\"").is_err());
        assert!(serde_json::from_str::<Stage>("\"Unknown\"").is_err());
        assert_eq!(StateLens::ALL.len(), 10);
        assert_eq!(StateLens::Meta.as_str(), "meta");
        assert_eq!(StateLens::SystemState.as_str(), "system_state");
        assert_eq!(
            serde_json::to_string(&StateLens::Physical).expect("json"),
            "\"physical\""
        );
    }

    #[test]
    fn cadence_requires_a_positive_interval_and_is_due_on_schedule() {
        assert_eq!(Cadence::EVERY_TICK.ticks(), 1);
        assert!(matches!(
            Cadence::every(0),
            Err(DomainError::ZeroCadenceInterval)
        ));
        let cadence = Cadence::every(5).expect("valid cadence");
        assert_eq!(cadence.ticks(), 5);
        assert!(!cadence.is_due(Tick::ZERO, Tick::new(4)));
        assert!(cadence.is_due(Tick::ZERO, Tick::new(5)));
        assert!(cadence.is_due(Tick::ZERO, Tick::new(6)));
        assert!(!cadence.is_due(Tick::new(10), Tick::new(14)));
        assert!(cadence.is_due(Tick::new(10), Tick::new(15)));
        // A large interval still fits in a u64 tick: the due check must neither wrap into an
        // early run nor saturate into a permanent "never due".
        let huge = Cadence::every(u32::MAX).expect("valid cadence");
        assert!(!huge.is_due(Tick::ZERO, Tick::new(u64::from(u32::MAX) - 1)));
        assert!(huge.is_due(Tick::ZERO, Tick::new(u64::from(u32::MAX))));

        assert_eq!(serde_json::to_string(&cadence).expect("json"), "5");
        assert_eq!(serde_json::from_str::<Cadence>("5").expect("json"), cadence);
        assert!(serde_json::from_str::<Cadence>("0").is_err());
        assert_eq!(Cadence::default(), Cadence::EVERY_TICK);
    }

    #[test]
    fn system_descriptor_validates_duplicate_lenses() {
        const READS: &[StateLens] = &[StateLens::Physical, StateLens::Economy];
        const WRITES: &[StateLens] = &[StateLens::Economy, StateLens::Economy];
        let descriptor = SystemMetaDescriptor::new(
            SystemId::new(7),
            Stage::DerivePhysical,
            READS,
            WRITES,
            Cadence::every(3).expect("valid"),
            SchemaVersion::CURRENT,
            true,
        );
        assert_eq!(descriptor.id.get(), 7);
        assert_eq!(descriptor.stage, Stage::DerivePhysical);
        assert!(descriptor.parallel_safe);
        assert!(matches!(
            descriptor.validate(),
            Err(DomainError::DuplicateLens { list: "writes", .. })
        ));

        let clean = SystemMetaDescriptor::new(
            SystemId::new(8),
            Stage::Sense,
            READS,
            &[StateLens::Economy],
            Cadence::EVERY_TICK,
            SchemaVersion::CURRENT,
            false,
        );
        assert_eq!(clean.validate(), Ok(()));
        assert_eq!(clean.reads, READS);

        let empty = SystemMetaDescriptor::new(
            SystemId::ZERO,
            Stage::ValidateInputs,
            NO_LENSES,
            NO_LENSES,
            Cadence::EVERY_TICK,
            SchemaVersion::CURRENT,
            false,
        );
        assert_eq!(empty.validate(), Ok(()));

        let json = serde_json::to_string(&clean).expect("json");
        assert!(json.contains("\"stage\":\"Sense\""));
        assert_eq!(
            serde_json::to_string(&clean).expect("json"),
            json,
            "serialization must be byte stable"
        );
    }
}
