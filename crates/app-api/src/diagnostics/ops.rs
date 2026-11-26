//! Lifecycle operation counters (CAP-114 remainder).
//!
//! `docs` §4.4 freezes the [`Metric`](super::metrics::Metric) set at eight counters, and none
//! of them answers the question a diagnostics panel actually gets asked first: *did the
//! app take the path I think it took?* "Open a world", "export", "import" and "read the
//! narrative" have no §4.4 counter, so this module keeps a **separate**, equally closed set
//! of six operation counters.
//!
//! Keeping them apart is deliberate:
//!
//! - the §4.4 set stays byte-for-byte what the contract says (`Metric::ALL` is still eight),
//!   so nothing that consumes `metrics` has to change;
//! - the operation counters appear in the package under their own `operations` block, where
//!   they read as "what the process did", not "what the model produced".
//!
//! Every counter here is an **attempt** counter: a failed export still increments
//! `world.export`, because "the user pressed export and it failed" is exactly the fact the
//! diagnostics package needs to record. A counter that only counted successes would read `0`
//! in the one situation someone is looking at it.

use std::sync::atomic::{AtomicU64, Ordering};

use super::metrics::MetricCount;

/// One counted lifecycle operation.
///
/// The set is closed on purpose: a `&str` name would let a typo create a counter that no
/// panel ever renders, and the wire block must have exactly one row per operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagnosticsOp {
    /// `projection::list_worlds` was called.
    WorldList,
    /// `Workspace::projection_query` opened a world.
    WorldOpen,
    /// `projection::projection_query` built a page.
    ProjectionQuery,
    /// `export::export_world` was attempted.
    WorldExport,
    /// `export::import_world` was attempted.
    WorldImport,
    /// `narrative::narrative_batch` was attempted.
    NarrativeQuery,
}

impl DiagnosticsOp {
    /// Every operation, sorted by [`DiagnosticsOp::name`].
    pub const ALL: [DiagnosticsOp; 6] = [
        DiagnosticsOp::NarrativeQuery,
        DiagnosticsOp::ProjectionQuery,
        DiagnosticsOp::WorldExport,
        DiagnosticsOp::WorldImport,
        DiagnosticsOp::WorldList,
        DiagnosticsOp::WorldOpen,
    ];

    /// The stable wire name of the operation.
    pub const fn name(self) -> &'static str {
        match self {
            DiagnosticsOp::WorldList => "world.list",
            DiagnosticsOp::WorldOpen => "world.open",
            DiagnosticsOp::ProjectionQuery => "projection.query",
            DiagnosticsOp::WorldExport => "world.export",
            DiagnosticsOp::WorldImport => "world.import",
            DiagnosticsOp::NarrativeQuery => "narrative.query",
        }
    }

    /// Parses a wire name back into its operation.
    pub fn parse(value: &str) -> Option<DiagnosticsOp> {
        DiagnosticsOp::ALL.into_iter().find(|op| op.name() == value)
    }

    /// The index of this operation's counter, used by [`Operations`].
    const fn index(self) -> usize {
        self as usize
    }
}

/// The process-wide set of operation counters.
#[derive(Debug)]
pub struct Operations {
    counters: [AtomicU64; DiagnosticsOp::ALL.len()],
}

impl Operations {
    /// A zeroed counter set.
    pub const fn new() -> Self {
        Self {
            counters: [
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
            ],
        }
    }

    /// Counts one operation.
    pub fn record(&self, op: DiagnosticsOp) {
        self.counters[op.index()].fetch_add(1, Ordering::Relaxed);
    }

    /// Counts `by` occurrences of one operation.
    pub fn record_by(&self, op: DiagnosticsOp, by: u64) {
        self.counters[op.index()].fetch_add(by, Ordering::Relaxed);
    }

    /// Reads one operation's count.
    pub fn get(&self, op: DiagnosticsOp) -> u64 {
        self.counters[op.index()].load(Ordering::Relaxed)
    }

    /// Takes a wire snapshot with exactly one row per operation, sorted by name.
    pub fn snapshot(&self) -> OperationsSnapshot {
        OperationsSnapshot {
            operations: DiagnosticsOp::ALL
                .into_iter()
                .map(|op| MetricCount {
                    name: op.name().to_owned(),
                    value: self.get(op).to_string(),
                })
                .collect(),
        }
    }
}

impl Default for Operations {
    fn default() -> Self {
        Self::new()
    }
}

/// The `operations` block of the diagnostics package.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationsSnapshot {
    /// One `{name, value}` row per operation, sorted by name.
    pub operations: Vec<MetricCount>,
}

impl OperationsSnapshot {
    /// Reads one operation's value by name.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.operations
            .iter()
            .find(|row| row.name == name)
            .map(|row| row.value.as_str())
    }
}

/// The process-wide operation counters.
pub fn global() -> &'static Operations {
    static GLOBAL: Operations = Operations::new();
    &GLOBAL
}

/// Takes a snapshot of the process-wide operation counters.
pub fn snapshot() -> OperationsSnapshot {
    global().snapshot()
}

/// The stable reason the export endpoint returns when diagnostics are switched off.
pub const REASON_DISABLED: &str = "diagnostics-disabled";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_operation_set_is_exactly_the_contract_set() {
        const EXPECTED: [&str; 6] = [
            "narrative.query",
            "projection.query",
            "world.export",
            "world.import",
            "world.list",
            "world.open",
        ];
        got_names_are(EXPECTED);
    }

    fn got_names_are(expected: [&str; 6]) {
        let names: Vec<&str> = DiagnosticsOp::ALL.iter().map(|op| op.name()).collect();
        assert_eq!(names, expected.to_vec());
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, names, "ALL must stay sorted by name");
    }

    #[test]
    fn every_name_parses_back_to_its_operation() {
        for op in DiagnosticsOp::ALL {
            assert_eq!(DiagnosticsOp::parse(op.name()), Some(op));
        }
        assert_eq!(DiagnosticsOp::parse("world.delete"), None);
        assert_eq!(DiagnosticsOp::parse(""), None);
    }

    #[test]
    fn recording_moves_exactly_one_counter() {
        let operations = Operations::new();
        operations.record(DiagnosticsOp::WorldExport);
        operations.record(DiagnosticsOp::WorldExport);
        operations.record_by(DiagnosticsOp::NarrativeQuery, 3);

        assert_eq!(operations.get(DiagnosticsOp::WorldExport), 2);
        assert_eq!(operations.get(DiagnosticsOp::NarrativeQuery), 3);
        assert_eq!(operations.get(DiagnosticsOp::WorldOpen), 0);

        let snapshot = operations.snapshot();
        assert_eq!(snapshot.operations.len(), DiagnosticsOp::ALL.len());
        assert_eq!(snapshot.get("world.export"), Some("2"));
        assert_eq!(snapshot.get("narrative.query"), Some("3"));
        assert_eq!(snapshot.get("world.list"), Some("0"));
        assert_eq!(snapshot.get("world.delete"), None);
    }

    #[test]
    fn a_snapshot_is_one_row_per_operation_in_name_order() {
        let snapshot = Operations::new().snapshot();
        let names: Vec<&str> = snapshot
            .operations
            .iter()
            .map(|row| row.name.as_str())
            .collect();
        let expected: Vec<&str> = DiagnosticsOp::ALL.iter().map(|op| op.name()).collect();
        assert_eq!(names, expected);
        for row in &snapshot.operations {
            assert_eq!(row.value, "0");
            assert!(row.value.chars().all(|ch| ch.is_ascii_digit()));
        }
    }
}
