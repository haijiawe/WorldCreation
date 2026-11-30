//! 在解析或存储之前限定不可信输入的边界（契约规则 4）。
//!
//! agent 提出的一切在被限定之前都是敌意的：工具调用的文本、其参数中的
//! 字符串、该参数树的结构。适用两项限制，且两者都在
//! 取值到达任何其他代码*之前*被检查：
//!
//! * 任何单个字符串（值或对象键）都不得超过 [`MAX_STRING_BYTES`]（8 KiB）；
//! * 任何值树的嵌套深度都不得超过 [`MAX_NESTING_DEPTH`]（16）。
//!
//! 第三项更粗的限制约束原始文本（[`MAX_INPUT_TEXT_BYTES`]，64 KiB），因此
//! 数兆字节的 payload 会因长度比较而被拒绝，而不是被交给
//! JSON 解析器。
//!
//! # 深度是定义出来的，而非假定的
//!
//! 标量是深度 0。数组或对象比其最深的子节点多一，因此 `{}` 是
//! 深度 1，`{"a":{"b":1}}` 是深度 2。该限制是闭区间：深度 16 被接受，深度
//! 17 为 [`UntrustedInput`]。该边界的两侧都有测试。
//!
//! # 为何用显式栈遍历
//!
//! 检查运行在攻击者可控的数据上，因此它绝不能按攻击者可控的
//! 深度递归。`serde_json` 自带的解析器默认拒绝深于 128 的树，这已经
//! 限定了遍历；改为迭代遍历意味着即使该解析器设置
//! 日后被放宽，这个界限依然成立。
//!
//! # 路径经过净化
//!
//! 违规报告携带形如 `$.a[2].b` 的路径，由索引与键构建，键中每个
//! 非 `[A-Za-z0-9_-]` 字节替换为 `_`，且每个键截到 24 个字符。因此敌意的键
//! 无法把换行、控制字符或无限长的文本注入一行日志或
//! trace 详情。

use core::fmt;

use serde_json::Value;

/// 工具输入中任何单个字符串的最大字节长度。
pub const MAX_STRING_BYTES: usize = 8 * 1024;

/// 工具输入的最大嵌套深度。深度 16 允许，17 不允许。
pub const MAX_NESTING_DEPTH: usize = 16;

/// 工具输入原始 JSON 文本的最大字节长度。
///
/// 这是解析前的前置守卫，而非逐字符串规则：它让巨大的 payload
/// 在解析器为其分配树之前就被拦下。
pub const MAX_INPUT_TEXT_BYTES: usize = 64 * 1024;

/// 上报路径中保留的对象键最大字符数。
const PATH_KEY_CHARS: usize = 24;

/// 越过了哪项限制。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UntrustedKind {
    /// 某个字符串（值或键）长于 [`MAX_STRING_BYTES`]。
    StringTooLong,
    /// 树的嵌套深度超过 [`MAX_NESTING_DEPTH`]。
    TooDeep,
    /// 原始 JSON 文本长于 [`MAX_INPUT_TEXT_BYTES`]。
    TextTooLong,
}

impl UntrustedKind {
    /// 用于 trace 详情的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StringTooLong => "string_too_long",
            Self::TooDeep => "too_deep",
            Self::TextTooLong => "text_too_long",
        }
    }
}

/// 规则 4 的一次具体违规。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntrustedInput {
    /// 越过了哪项限制。
    pub kind: UntrustedKind,
    /// 在何处越过，已为日志净化（根为 `$`）。
    pub path: String,
    /// 观察到的尺寸（字节或深度，与 `kind` 对应）。
    pub observed: usize,
    /// 被越过的限制。
    pub limit: usize,
}

impl UntrustedInput {
    /// 可安全放入 trace 详情的一行摘要。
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

/// 将工具输入的原始 JSON 文本与解析前长度上限比对。
///
/// # Errors
///
/// [`UntrustedInput`]，类型为 [`UntrustedKind::TextTooLong`]。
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

/// 将已解析的工具输入与逐字符串限制及深度限制比对。
///
/// # Errors
///
/// 返回描述首个违规字符串或所发现最深路径的 [`UntrustedInput`]。对象
/// 键也按字符串检查：1 MiB 的键与 1 MiB 的值同样是一份载荷。
pub fn check_value(value: &Value) -> Result<(), UntrustedInput> {
    // （值、深度、路径）——显式栈，因此深度由数据而非我们的调用栈所限。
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

/// 为日志路径渲染一个键：字母数字、`-` 与 `_` 保留，其他一律变为 `_`，
/// 结果截到 [`PATH_KEY_CHARS`]。
///
/// 与 [`crate::schema`] 共用，后者把属性名放进违规路径。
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
        // 一个只含控制字符与分隔符的键，因此违规路径就是
        // 净化后的键；对值本身执行 check_ok，断言针对的是净化器。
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
