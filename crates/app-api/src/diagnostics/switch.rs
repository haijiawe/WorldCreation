//! The `diagnostics.enabled` switch (CAP-114).
//!
//! Diagnostics are useful exactly when they do not change behaviour, and useless when the
//! user cannot turn them off. This module owns the one process-wide flag that decides
//! whether *counting* happens, and the two seams production code is allowed to call:
//! [`record`] for a §4.4 counter and [`record_op`] for a lifecycle operation.
//!
//! The switch deliberately does **not** gate [`super::errors::record_error`]: the recent
//! error ring is evidence about a failure, and a user who turns diagnostics off must still
//! be able to see why the app refused their last action. Turning diagnostics off stops
//! *growth of counters*, not the recording of faults.
//!
//! Default is **on**. Shipping this off by default would be indistinguishable from not
//! having diagnostics at all: every counter would read `0` and the panel would have nothing
//! to show.

use std::sync::atomic::{AtomicBool, Ordering};

use super::metrics::{Metric, global as global_metrics};
use super::ops::{DiagnosticsOp, global as global_operations};

/// The environment variable that overrides the switch at startup.
///
/// Read once by the host process; the panel cannot change it, because a switch that the
/// UI can flip is a switch a bug can flip.
pub const ENV_VARIABLE: &str = "WORLDCREATION_DIAGNOSTICS";

/// Whether diagnostics counting is on right now.
static ENABLED: AtomicBool = AtomicBool::new(true);

/// Whether diagnostics counting is currently enabled.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Sets the switch and returns its **previous** value.
///
/// Returning the old value is what makes the flag testable: a test can flip it, assert the
/// disabled behaviour, then restore whatever the process had before instead of assuming the
/// default.
pub fn set_enabled(value: bool) -> bool {
    ENABLED.swap(value, Ordering::Relaxed)
}

/// Parses the text of [`ENV_VARIABLE`] into a switch value.
///
/// `None` means "no opinion": an unrecognised value must not silently disable
/// diagnostics, so the caller keeps the current state.
pub fn parse_override(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "0" | "false" | "off" | "no" => Some(false),
        "1" | "true" | "on" | "yes" => Some(true),
        _ => None,
    }
}

/// Applies [`ENV_VARIABLE`] if it is set and parseable, returning the value it set.
///
/// Called once from the host's startup path. Tests never mutate process environment (it is
/// not thread-safe), so this function is thin enough that only `parse_override` is pinned
/// by tests.
pub fn apply_environment_override() -> Option<bool> {
    let raw = std::env::var(ENV_VARIABLE).ok()?;
    let value = parse_override(&raw)?;
    set_enabled(value);
    Some(value)
}

/// Counts one §4.4 metric, unless diagnostics are disabled.
///
/// This is the only counting seam production code calls. When the switch is off the call is
/// a no-op: no increment, no panic, no allocation.
pub fn record(metric: Metric) {
    if enabled() {
        global_metrics().record(metric);
    }
}

/// Counts `by` occurrences of one §4.4 metric, unless diagnostics are disabled.
pub fn record_by(metric: Metric, by: u64) {
    if enabled() {
        global_metrics().record_by(metric, by);
    }
}

/// Counts one lifecycle operation, unless diagnostics are disabled.
pub fn record_op(op: DiagnosticsOp) {
    if enabled() {
        global_operations().record(op);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The "default is on" property is asserted by the integration tests in
    // `tests/diagnostics_production.rs`, which run in their own process and therefore cannot
    // observe another test's temporary flip.

    #[test]
    fn recognised_overrides_are_parsed() {
        for value in ["0", "false", "off", "no", "FALSE", " off "] {
            assert_eq!(parse_override(value), Some(false), "{value:?}");
        }
        for value in ["1", "true", "on", "yes", "TRUE", " on "] {
            assert_eq!(parse_override(value), Some(true), "{value:?}");
        }
    }

    #[test]
    fn unrecognised_overrides_are_not_an_opinion() {
        for value in ["", "maybe", "2", "enabled", "onn", "yes-please"] {
            assert_eq!(parse_override(value), None, "{value:?}");
        }
    }

    #[test]
    fn setting_the_switch_returns_the_previous_value() {
        // Serialised by the crate-wide switch lock in `tests/diagnostics_export.rs`; a unit
        // test may not assume it is the only one running, so it restores in a guard.
        struct Restore(bool);
        impl Drop for Restore {
            fn drop(&mut self) {
                set_enabled(self.0);
            }
        }

        let _restore = Restore(enabled());
        let before = set_enabled(false);
        assert!(before);
        assert!(!enabled());
        let previous = set_enabled(true);
        assert!(!previous);
        assert!(enabled());
    }
}
