//! 生命周期操作计数器（CAP-114 的剩余部分）。
//!
//! `docs` §4.4 把 [`Metric`](super::metrics::Metric) 集合冻结为八个计数器，而其中没有
//! 任何一个回答诊断面板最常被问到的第一个问题：*这个应用
//! 走的是我以为的那条路径吗？*“打开一个世界”“导出”“导入”与“读取
//! 叙事”都没有 §4.4 计数器，因此本模块维护一套 **独立的**、同样封闭的
//! 六项操作计数器。
//!
//! 刻意把它们分开：
//!
//! - §4.4 集合逐字节保持契约所说的样子（`Metric::ALL` 仍是八个），
//!   因此任何消费 `metrics` 的东西都不必改动；
//! - 操作计数器出现在包中它们自己的 `operations` 块下，在那里
//!   它们读起来是“进程做了什么”，而不是“模型产出了什么”。
//!
//! 这里的每个计数器都是 **尝试** 计数器：一次失败的导出仍会增加
//! `world.export`，因为“用户按了导出而它失败了”正是诊断包
//! 需要记录的事实。只统计成功次数的计数器，会读到 `0`
//! 在有人正盯着它的那个情形下。

use std::sync::atomic::{AtomicU64, Ordering};

use super::metrics::MetricCount;

/// 一次被计数的生命周期操作。
///
/// 该集合刻意封闭：用 `&str` 名字会让一个笔误创建出一个任何
/// 面板都不会渲染的计数器，而线上块必须每个操作恰好一行。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagnosticsOp {
    /// `projection::list_worlds` 被调用过。
    WorldList,
    /// `Workspace::projection_query` 打开过一个世界。
    WorldOpen,
    /// `projection::projection_query` 构建过页。
    ProjectionQuery,
    /// `export::export_world` 被尝试过。
    WorldExport,
    /// `export::import_world` 被尝试过。
    WorldImport,
    /// `narrative::narrative_batch` 被尝试过。
    NarrativeQuery,
}

impl DiagnosticsOp {
    /// 所有操作，按 [`DiagnosticsOp::name`] 排序。
    pub const ALL: [DiagnosticsOp; 6] = [
        DiagnosticsOp::NarrativeQuery,
        DiagnosticsOp::ProjectionQuery,
        DiagnosticsOp::WorldExport,
        DiagnosticsOp::WorldImport,
        DiagnosticsOp::WorldList,
        DiagnosticsOp::WorldOpen,
    ];

    /// 操作的稳定线上名。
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

    /// 把线上名解析回其操作。
    pub fn parse(value: &str) -> Option<DiagnosticsOp> {
        DiagnosticsOp::ALL.into_iter().find(|op| op.name() == value)
    }

    /// 该操作计数器的索引，供 [`Operations`] 使用。
    const fn index(self) -> usize {
        self as usize
    }
}

/// 进程级的操作计数器集合。
#[derive(Debug)]
pub struct Operations {
    counters: [AtomicU64; DiagnosticsOp::ALL.len()],
}

impl Operations {
    /// 一套清零的计数器。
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

    /// 计数一次操作。
    pub fn record(&self, op: DiagnosticsOp) {
        self.counters[op.index()].fetch_add(1, Ordering::Relaxed);
    }

    /// 计数某操作的 `by` 次出现。
    pub fn record_by(&self, op: DiagnosticsOp, by: u64) {
        self.counters[op.index()].fetch_add(by, Ordering::Relaxed);
    }

    /// 读取某操作的计数。
    pub fn get(&self, op: DiagnosticsOp) -> u64 {
        self.counters[op.index()].load(Ordering::Relaxed)
    }

    /// 取一份线上快照，每个操作恰好一行，按名字排序。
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

/// 诊断包的 `operations` 块。
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationsSnapshot {
    /// 每个操作一行 `{name, value}`，按名字排序。
    pub operations: Vec<MetricCount>,
}

impl OperationsSnapshot {
    /// 按名字读取某操作的值。
    pub fn get(&self, name: &str) -> Option<&str> {
        self.operations
            .iter()
            .find(|row| row.name == name)
            .map(|row| row.value.as_str())
    }
}

/// 进程级操作计数器。
pub fn global() -> &'static Operations {
    static GLOBAL: Operations = Operations::new();
    &GLOBAL
}

/// 取一份进程级操作计数器的快照。
pub fn snapshot() -> OperationsSnapshot {
    global().snapshot()
}

/// 诊断被关闭时导出端点返回的稳定理由。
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
