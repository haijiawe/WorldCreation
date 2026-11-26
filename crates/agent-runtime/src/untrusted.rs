//! Bounding untrusted input before it is parsed or stored (contract rule 4).
//!
//! Everything an agent proposes is hostile until bounded: the text of a tool call, the strings
//! inside its arguments, the shape of that argument tree. Two limits apply, and both are
//! checked *before* the value reaches any other code:
//!
//! * no single string (value or object key) may exceed [`MAX_STRING_BYTES`] (8 KiB);
//! * no value tree may nest deeper than [`MAX_NESTING_DEPTH`] (16).
//!
//! A third, coarser limit bounds the raw text ([`MAX_INPUT_TEXT_BYTES`], 64 KiB) so a
//! multi-megabyte payload is rejected by a length comparison instead of being handed to the
//! JSON parser at all.
//!
//! # Depth is defined, not assumed
//!
//! A scalar is depth 0. An array or object is one more than its deepest child, so `{}` is
//! depth 1 and `{"a":{"b":1}}` is depth 2. The limit is inclusive: depth 16 is accepted, depth
//! 17 is [`UntrustedInput`]. Both sides of that boundary are tested.
//!
//! # Why walk with an explicit stack
//!
//! The check runs on attacker-controlled data, so it must not recurse on attacker-controlled
//! depth. `serde_json`'s own parser refuses trees deeper than 128 by default, which already
//! bounds the walk; walking iteratively means the bound holds even if that parser setting is
//! relaxed later.
//!
//! # Paths are sanitised
//!
//! Violation reports carry a path like `$.a[2].b`, built from indices and from keys with every
//! non-`[A-Za-z0-9_-]` byte replaced by `_` and each key cut to 24 characters. A hostile key
//! therefore cannot inject newlines, control characters or unbounded text into a log line or
//! trace detail.

use core::fmt;

use serde_json::Value;

/// Maximum length in bytes of any one string inside a tool input.
pub const MAX_STRING_BYTES: usize = 8 * 1024;

/// Maximum nesting depth of a tool input. Depth 16 is allowed, 17 is not.
pub const MAX_NESTING_DEPTH: usize = 16;

/// Maximum length in bytes of the raw JSON text of a tool input.
///
/// This is a pre-parse guard, not the per-string rule: it stops an enormous payload before the
/// parser allocates a tree for it.
pub const MAX_INPUT_TEXT_BYTES: usize = 64 * 1024;

/// Maximum number of characters of an object key kept in a reported path.
const PATH_KEY_CHARS: usize = 24;

/// Which limit was crossed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UntrustedKind {
    /// A string (value or key) is longer than [`MAX_STRING_BYTES`].
    StringTooLong,
    /// The tree nests deeper than [`MAX_NESTING_DEPTH`].
    TooDeep,
    /// The raw JSON text is longer than [`MAX_INPUT_TEXT_BYTES`].
    TextTooLong,
}

impl UntrustedKind {
    /// The stable lowercase name used in trace details.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StringTooLong => "string_too_long",
            Self::TooDeep => "too_deep",
            Self::TextTooLong => "text_too_long",
        }
    }
}

/// A concrete violation of rule 4.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntrustedInput {
    /// Which limit was crossed.
    pub kind: UntrustedKind,
    /// Where it was crossed, sanitised for logging (`$` for the root).
    pub path: String,
    /// The observed size (bytes or depth, matching `kind`).
    pub observed: usize,
    /// The limit that was crossed.
    pub limit: usize,
}

impl UntrustedInput {
    /// A one-line summary safe to put in a trace detail.
    #[must_use]
    pub fn summary(&self) -> String {
        match self.kind {
            UntrustedKind::StringTooLong => format!(
                "string of {} bytes at {} exceeds the {}-byte limit",
                self.observed, self.path, self.limit
            ),
            UntrustedKind::TooDeep => format!(
                "nesting depth {} at {} exceeds the limit of {}",
                self.observed, self.path, self.limit
            ),
            UntrustedKind::TextTooLong => format!(
                "input text of {} bytes exceeds the {}-byte limit",
                self.observed, self.limit
            ),
        }
    }
}

impl fmt::Display for UntrustedInput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.summary())
    }
}

impl std::error::Error for UntrustedInput {}

/// Check the raw JSON text of a tool input against the pre-parse length bound.
///
/// # Errors
///
/// [`UntrustedInput`] with [`UntrustedKind::TextTooLong`].
pub fn check_text(text: &str) -> Result<(), UntrustedInput> {
    if text.len() > MAX_INPUT_TEXT_BYTES {
        return Err(UntrustedInput {
            kind: UntrustedKind::TextTooLong,
            path: "$".to_owned(),
            observed: text.len(),
            limit: MAX_INPUT_TEXT_BYTES,
        });
    }
    Ok(())
}

/// Check a parsed tool input against the per-string and depth limits.
///
/// # Errors
///
/// [`UntrustedInput`] describing the first offending string or the deepest path found. Object
/// keys are checked as strings too: a 1 MiB key is as much of a payload as a 1 MiB value.
pub fn check_value(value: &Value) -> Result<(), UntrustedInput> {
    // (value, depth, path) — an explicit stack so depth is bounded by data, not by our stack.
    let mut stack: Vec<(&Value, usize, String)> = vec![(value, 0, "$".to_owned())];
    while let Some((current, depth, path)) = stack.pop() {
        match current {
            Value::String(text) => {
                if text.len() > MAX_STRING_BYTES {
                    return Err(UntrustedInput {
                        kind: UntrustedKind::StringTooLong,
                        path,
                        observed: text.len(),
                        limit: MAX_STRING_BYTES,
                    });
                }
            }
            Value::Array(items) => {
                let next_depth = depth + 1;
                if next_depth > MAX_NESTING_DEPTH {
                    return Err(UntrustedInput {
                        kind: UntrustedKind::TooDeep,
                        path,
                        observed: next_depth,
                        limit: MAX_NESTING_DEPTH,
                    });
                }
                for (index, item) in items.iter().enumerate().rev() {
                    stack.push((item, next_depth, format!("{path}[{index}]")));
                }
            }
            Value::Object(entries) => {
                let next_depth = depth + 1;
                if next_depth > MAX_NESTING_DEPTH {
                    return Err(UntrustedInput {
                        kind: UntrustedKind::TooDeep,
                        path,
                        observed: next_depth,
                        limit: MAX_NESTING_DEPTH,
                    });
                }
                for (key, item) in entries.iter().rev() {
                    if key.len() > MAX_STRING_BYTES {
                        return Err(UntrustedInput {
                            kind: UntrustedKind::StringTooLong,
                            path: format!("{path}.[key of {} bytes]", key.len()),
                            observed: key.len(),
                            limit: MAX_STRING_BYTES,
                        });
                    }
                    stack.push((item, next_depth, format!("{path}.{}", sanitise_key(key))));
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
    Ok(())
}

/// Render a key for a log path: alphanumerics, `-` and `_` survive, anything else becomes `_`,
/// and the result is cut to [`PATH_KEY_CHARS`].
///
/// Shared with [`crate::schema`], which puts property names into violation paths.
pub(crate) fn sanitise_key(key: &str) -> String {
    let mut rendered = String::with_capacity(key.len().min(PATH_KEY_CHARS));
    for character in key.chars() {
        if rendered.len() >= PATH_KEY_CHARS {
            break;
        }
        if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
            rendered.push(character);
        } else {
            rendered.push('_');
        }
    }
    if rendered.is_empty() {
        rendered.push('_');
    }
    rendered
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_string_exactly_at_the_limit_is_accepted() {
        let value = json!({ "note": "x".repeat(MAX_STRING_BYTES) });
        assert!(check_value(&value).is_ok(), "8 KiB exactly must pass");
    }

    #[test]
    fn a_string_one_byte_over_the_limit_is_rejected() {
        let value = json!({ "note": "x".repeat(MAX_STRING_BYTES + 1) });
        let error = check_value(&value).expect_err("must reject");
        assert_eq!(error.kind, UntrustedKind::StringTooLong);
        assert_eq!(error.observed, MAX_STRING_BYTES + 1);
        assert_eq!(error.limit, MAX_STRING_BYTES);
        assert!(
            error.path.contains("note"),
            "path names the field: {}",
            error.path
        );
    }

    #[test]
    fn depth_sixteen_is_accepted_and_seventeen_is_rejected() {
        fn nested(depth: usize) -> Value {
            let mut value = json!(0);
            for _ in 0..depth {
                value = json!({ "n": value });
            }
            value
        }
        assert!(
            check_value(&nested(MAX_NESTING_DEPTH)).is_ok(),
            "depth 16 is allowed"
        );
        let error = check_value(&nested(MAX_NESTING_DEPTH + 1)).expect_err("depth 17");
        assert_eq!(error.kind, UntrustedKind::TooDeep);
        assert_eq!(error.observed, MAX_NESTING_DEPTH + 1);
        assert_eq!(error.limit, MAX_NESTING_DEPTH);
    }

    #[test]
    fn arrays_count_towards_depth_and_are_reported_by_index() {
        let mut value = json!(0);
        for _ in 0..=MAX_NESTING_DEPTH {
            value = json!([value]);
        }
        let error = check_value(&value).expect_err("arrays nest too");
        assert_eq!(error.kind, UntrustedKind::TooDeep);
        assert!(error.path.starts_with("$[0]"), "path is {}", error.path);
    }

    #[test]
    fn scalar_roots_and_flat_objects_are_fine() {
        for value in [
            json!(null),
            json!(true),
            json!(12),
            json!([]),
            json!({}),
            json!({"a": 1}),
        ] {
            assert!(check_value(&value).is_ok(), "{value} should pass");
        }
    }

    #[test]
    fn an_over_long_object_key_is_rejected() {
        let mut object = serde_json::Map::new();
        object.insert("k".repeat(MAX_STRING_BYTES + 1), json!(1));
        let error = check_value(&Value::Object(object)).expect_err("keys are strings too");
        assert_eq!(error.kind, UntrustedKind::StringTooLong);
        assert!(error.path.contains("key of"), "path is {}", error.path);
    }

    #[test]
    fn hostile_keys_cannot_inject_control_characters_into_a_path() {
        let value = json!({ "a\nb\tc": "fine" });
        // A key that only contains control characters and separators, so the violation path is
        // the sanitised key; check_ok on the value itself, the assertion is about sanitiser.
        assert_eq!(sanitise_key("a\nb\tc"), "a_b_c");
        assert_eq!(sanitise_key("$../\\evil"), "_____evil");
        assert!(sanitise_key("x".repeat(100).as_str()).len() <= PATH_KEY_CHARS);
        assert!(check_value(&value).is_ok());
    }

    #[test]
    fn text_bound_is_checked_before_parsing() {
        assert!(check_text("{}").is_ok());
        let oversized = " ".repeat(MAX_INPUT_TEXT_BYTES + 1);
        let error = check_text(&oversized).expect_err("must reject");
        assert_eq!(error.kind, UntrustedKind::TextTooLong);
        assert_eq!(error.limit, MAX_INPUT_TEXT_BYTES);
    }

    #[test]
    fn violation_summaries_stay_short_and_name_the_limit() {
        let error = UntrustedInput {
            kind: UntrustedKind::TooDeep,
            path: "$.a.b".to_owned(),
            observed: 17,
            limit: MAX_NESTING_DEPTH,
        };
        let summary = error.summary();
        assert!(
            summary.len() < 200,
            "trace detail must stay short: {summary}"
        );
        assert!(summary.contains("17"));
        assert_eq!(error.to_string(), summary);
    }
}
