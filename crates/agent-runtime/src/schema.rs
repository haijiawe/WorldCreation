//! 面向工具输入的一个小巧而严格的 JSON Schema 子集。
//!
//! # 为什么不用完整的 JSON Schema crate
//!
//! 依赖冻结后没有可用的 JSON Schema crate，而完整实现所需的代码远超这一小块的需要。这里需要的
//! 东西更窄也更严：在启动时校验某个工具的 `schema_json` 确实是本运行时能够执行的 schema，并在
//! 每次调用时按它校验参数。无法识别的关键字会被拒绝而非忽略——对工具作者以为已被执行的约束
//! 默不作声地忽略，是最危险的失败方向。
//!
//! # 支持的关键字
//!
//! `type`（字符串或字符串数组）、`properties`、`required`、`additionalProperties`（仅布尔）、
//! `items`、`enum`（标量成员）、`minLength`、`maxLength`、`minimum`、`maximum`，以及注解
//! `$schema`、`title` 和 `description`（仅记录在文本中，不做解释；绝不会从网络获取任何东西）。
//!
//! # 根结构
//!
//! 工具的参数都是具名字段，因此根必须是对象 schema（`"type": "object"`）。这与
//! `docs/08-security-capabilities.md` §6 一致：审批提示要展示"参数摘要和影响范围"，而匿名的
//! 位置参数根本没有摘要可展示。
//!
//! # 顺序保证
//!
//! [`Schema::validate`] 会与 schema 同步地递归遍历参数树。这样做之所以安全，仅仅是因为运行时
//! 会先调用 [`untrusted::check_value`](crate::untrusted::check_value)，把树的深度限制在 16 以内。
//! 切勿对无界的输入调用 `validate`。
//!
//! # 数字
//!
//! 比较使用 `f64`，与 JSON 数字一致。`minimum`/`maximum` 是闭区间边界。`integer` 类型会接受
//! 小数部分为零的 JSON 数字，这对应 `serde_json` 表示 `1.0` 的方式。

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::untrusted::sanitise_key;

/// *schema* 允许的最大嵌套深度。Schema 由工具开发者编写，所以这个上限既关乎安全，也同样关乎
/// 可读性：更深的层级在审批提示里根本没法看。
pub const MAX_SCHEMA_DEPTH: usize = 8;

/// 属性名在 schema 中的最大长度。
pub const MAX_PROPERTY_NAME_LEN: usize = 64;

/// 已通过启动校验的 schema。
#[derive(Debug, Clone, PartialEq)]
pub struct Schema {
    /// 解析后的根节点。私有字段：`Schema` 只能由 [`Schema::parse`] 产生，因此未经校验的树
    /// 永远无法被当作 `Schema` 使用。
    root: NodeSpec,
}

/// JSON Schema 定义、且本子集接受的类型名。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JsonType {
    /// JSON 对象。
    Object,
    /// JSON 数组。
    Array,
    /// JSON 字符串。
    String,
    /// JSON 数字（整数或小数）。
    Number,
    /// 没有小数部分的 JSON 数字。
    Integer,
    /// `true` 或 `false`。
    Boolean,
    /// `null`。
    Null,
}

impl JsonType {
    /// 解析单个类型名。
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "object" => Some(Self::Object),
            "array" => Some(Self::Array),
            "string" => Some(Self::String),
            "number" => Some(Self::Number),
            "integer" => Some(Self::Integer),
            "boolean" => Some(Self::Boolean),
            "null" => Some(Self::Null),
            _ => None,
        }
    }

    /// JSON Schema 中的写法。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::Array => "array",
            Self::String => "string",
            Self::Number => "number",
            Self::Integer => "integer",
            Self::Boolean => "boolean",
            Self::Null => "null",
        }
    }

    /// `value` 是否属于此类型。
    #[must_use]
    pub fn matches(self, value: &Value) -> bool {
        match (self, value) {
            (Self::Object, Value::Object(_))
            | (Self::Array, Value::Array(_))
            | (Self::String, Value::String(_))
            | (Self::Number, Value::Number(_))
            | (Self::Boolean, Value::Bool(_))
            | (Self::Null, Value::Null) => true,
            (Self::Integer, Value::Number(number)) => {
                number.as_i64().is_some() || number.as_u64().is_some() || {
                    number.as_f64().is_some_and(|float| float.fract() == 0.0)
                }
            }
            _ => false,
        }
    }
}

/// 一个已校验的 schema 节点。
#[derive(Debug, Clone, PartialEq)]
struct NodeSpec {
    /// 接受的类型；为空表示"任意类型"。
    types: Vec<JsonType>,
    /// 允许的取值，仅在给出 `enum` 时存在。
    enum_values: Vec<Value>,
    /// 声明的属性，按排序存放以保证报告结果确定。
    properties: BTreeMap<String, NodeSpec>,
    /// 必须出现的属性名。
    required: Vec<String>,
    /// 是否禁止未声明的属性。
    deny_additional: bool,
    /// 数组元素的 schema。
    items: Option<Box<NodeSpec>>,
    /// 字符串最小长度，单位为 Unicode 标量值。
    min_length: Option<usize>,
    /// 字符串最大长度，单位为 Unicode 标量值。
    max_length: Option<usize>,
    /// 数字的闭区间下界。
    minimum: Option<f64>,
    /// 数字的闭区间上界。
    maximum: Option<f64>,
}

impl NodeSpec {
    /// 一个不受约束的节点（`{}`）。
    fn any() -> Self {
        Self {
            types: Vec::new(),
            enum_values: Vec::new(),
            properties: BTreeMap::new(),
            required: Vec::new(),
            deny_additional: false,
            items: None,
            min_length: None,
            max_length: None,
            minimum: None,
            maximum: None,
        }
    }

    /// 声明的类型列表是否包含 `wanted`。
    fn declares(&self, wanted: JsonType) -> bool {
        self.types.contains(&wanted)
    }
}

/// schema 在启动时被拒绝的原因。
///
/// 每个变体都会写明 JSON 路径，因为修复必须落到工具的源码里，只给一句"invalid schema"会让
/// 作者漫无头绪地四处排查。
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SchemaError {
    /// 文本不是合法的 JSON。
    #[error("schema is not valid JSON at {path}: {reason}")]
    NotJson {
        /// 解析器放弃的位置。
        path: String,
        /// 解析器的报错信息。
        reason: String,
    },

    /// 根不是带 `"type": "object"` 的对象 schema。
    #[error("schema root {path} must be an object schema with \"type\": \"object\": {reason}")]
    InvalidRoot {
        /// 出问题的路径。
        path: String,
        /// 具体错在哪里。
        reason: String,
    },

    /// 本运行时未实现的关键字——直接拒绝而非忽略。
    #[error("unsupported schema keyword {keyword:?} at {path}")]
    UnknownKeyword {
        /// 关键字的文本。
        keyword: String,
        /// 它出现的位置。
        path: String,
    },

    /// 某个关键字的值形状不对，或类型名不可能存在。
    #[error("invalid value for {keyword:?} at {path}: {reason}")]
    InvalidKeywordValue {
        /// 值被拒绝的那个关键字。
        keyword: &'static str,
        /// 它出现的位置。
        path: String,
        /// 具体错在哪里。
        reason: String,
    },

    /// `required` 指定了 `properties` 从未声明的属性。
    ///
    /// JSON Schema 允许这样做（该属性只是必填且不受约束），但对工具输入而言这几乎总是拼写错误，
    /// 而这里的一个拼写错误，就意味着某个必填参数被无声地漏掉了校验。
    #[error("required property {name:?} at {path} is not declared in \"properties\"")]
    RequiredNotDeclared {
        /// 未声明的属性名。
        name: String,
        /// `required` 数组所在的位置。
        path: String,
    },

    /// schema 的嵌套深度超过了 [`MAX_SCHEMA_DEPTH`]。
    #[error("schema at {path} nests deeper than the limit of {limit}")]
    TooDeep {
        /// 越过上限的位置。
        path: String,
        /// 该上限。
        limit: usize,
    },
}

/// 参数被 schema 拒绝的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaViolation {
    /// 在参数树中的位置，已为记录日志做过净化。
    pub path: String,
    /// schema 期望的内容（用文字描述）。
    pub expectation: String,
}

impl SchemaViolation {
    /// 构造一个违规项。
    fn new(path: &str, expectation: impl Into<String>) -> Self {
        Self {
            path: path.to_owned(),
            expectation: expectation.into(),
        }
    }

    /// 可安全放入 trace 详情的一行摘要。
    #[must_use]
    pub fn summary(&self) -> String {
        format!("{} at {}", self.expectation, self.path)
    }
}

impl core::fmt::Display for SchemaViolation {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(&self.summary())
    }
}

impl std::error::Error for SchemaViolation {}

impl Schema {
    /// 解析并校验 schema 文本。
    ///
    /// # 错误
    ///
    /// 当文本不是 JSON、不是对象 schema、使用了本子集未实现的关键字，或携带了无法执行的值时，
    /// 返回 [`SchemaError`]。
    pub fn parse(text: &str) -> Result<Self, SchemaError> {
        let value: Value = serde_json::from_str(text).map_err(|error| SchemaError::NotJson {
            path: "$".to_owned(),
            reason: error.to_string(),
        })?;
        let Value::Object(root) = &value else {
            return Err(SchemaError::InvalidRoot {
                path: "$".to_owned(),
                reason: "the root must be a JSON object".to_owned(),
            });
        };
        let spec = parse_node(root, "$", 1)?;
        if !spec.declares(JsonType::Object) {
            return Err(SchemaError::InvalidRoot {
                path: "$".to_owned(),
                reason: "tool arguments must be an object, so \"type\" must include \"object\""
                    .to_owned(),
            });
        }
        Ok(Self { root: spec })
    }

    /// 用本 schema 校验一棵已解析的参数树。
    ///
    /// 调用方必须先对 `value` 做过深度限制（见模块文档）。
    #[must_use = "a schema violation must not be discarded"]
    pub fn validate(&self, value: &Value) -> Result<(), SchemaViolation> {
        validate_node(&self.root, value, "$")
    }

    /// 根对象已声明的属性名，已排序。
    ///
    /// 用于渲染审批提示（"arguments: `note`, `kind`"），而不必暴露 schema 树本身。
    pub fn root_fields(&self) -> impl Iterator<Item = &str> + '_ {
        self.root.properties.keys().map(String::as_str)
    }

    /// 根 schema 是否禁止未声明的属性。
    #[must_use]
    pub fn denies_additional_root_fields(&self) -> bool {
        self.root.deny_additional
    }
}

/// 本子集实现的关键字，以及它容忍的注解。
fn parse_node(
    object: &Map<String, Value>,
    path: &str,
    depth: usize,
) -> Result<NodeSpec, SchemaError> {
    if depth > MAX_SCHEMA_DEPTH {
        return Err(SchemaError::TooDeep {
            path: path.to_owned(),
            limit: MAX_SCHEMA_DEPTH,
        });
    }
    let mut spec = NodeSpec::any();
    for (keyword, value) in object {
        match keyword.as_str() {
            "type" => spec.types = parse_types(value, path)?,
            "properties" => spec.properties = parse_properties(value, path, depth)?,
            "required" => spec.required = parse_required(value, path)?,
            "additionalProperties" => {
                let Value::Bool(allow) = value else {
                    return Err(SchemaError::InvalidKeywordValue {
                        keyword: "additionalProperties",
                        path: path.to_owned(),
                        reason: "only a boolean is supported".to_owned(),
                    });
                };
                spec.deny_additional = !allow;
            }
            "items" => {
                let Value::Object(items) = value else {
                    return Err(SchemaError::InvalidKeywordValue {
                        keyword: "items",
                        path: path.to_owned(),
                        reason: "only a single element schema is supported".to_owned(),
                    });
                };
                spec.items = Some(Box::new(parse_node(
                    items,
                    &format!("{path}.items"),
                    depth + 1,
                )?));
            }
            "enum" => spec.enum_values = parse_enum(value, path)?,
            "minLength" => spec.min_length = Some(parse_count(value, "minLength", path)?),
            "maxLength" => spec.max_length = Some(parse_count(value, "maxLength", path)?),
            "minimum" => spec.minimum = Some(parse_number(value, "minimum", path)?),
            "maximum" => spec.maximum = Some(parse_number(value, "maximum", path)?),
            // 注解：只校验形状，不做其它解释。
            "$schema" | "title" | "description" => {
                if !value.is_string() {
                    return Err(SchemaError::InvalidKeywordValue {
                        keyword: "annotation",
                        path: path.to_owned(),
                        reason: format!("{keyword:?} must be a string"),
                    });
                }
            }
            other => {
                return Err(SchemaError::UnknownKeyword {
                    keyword: other.to_owned(),
                    path: path.to_owned(),
                });
            }
        }
    }
    check_keyword_coherence(&spec, path)?;
    Ok(spec)
}

/// 拒绝永远不可能生效的关键字/类型组合，这类组合几乎总是编写时的失误。
fn check_keyword_coherence(spec: &NodeSpec, path: &str) -> Result<(), SchemaError> {
    let typed = !spec.types.is_empty();
    if (spec.min_length.is_some() || spec.max_length.is_some())
        && typed
        && !spec.declares(JsonType::String)
    {
        return Err(SchemaError::InvalidKeywordValue {
            keyword: "minLength/maxLength",
            path: path.to_owned(),
            reason: "string bounds require \"string\" in \"type\"".to_owned(),
        });
    }
    if spec.items.is_some() && typed && !spec.declares(JsonType::Array) {
        return Err(SchemaError::InvalidKeywordValue {
            keyword: "items",
            path: path.to_owned(),
            reason: "\"items\" requires \"array\" in \"type\"".to_owned(),
        });
    }
    let numeric = spec.minimum.is_some() || spec.maximum.is_some();
    if numeric && typed && !(spec.declares(JsonType::Number) || spec.declares(JsonType::Integer)) {
        return Err(SchemaError::InvalidKeywordValue {
            keyword: "minimum/maximum",
            path: path.to_owned(),
            reason: "numeric bounds require \"number\" or \"integer\" in \"type\"".to_owned(),
        });
    }
    if let (Some(min), Some(max)) = (spec.min_length, spec.max_length)
        && min > max
    {
        return Err(SchemaError::InvalidKeywordValue {
            keyword: "minLength",
            path: path.to_owned(),
            reason: format!("minLength {min} is greater than maxLength {max}"),
        });
    }
    if let (Some(min), Some(max)) = (spec.minimum, spec.maximum)
        && min > max
    {
        return Err(SchemaError::InvalidKeywordValue {
            keyword: "minimum",
            path: path.to_owned(),
            reason: format!("minimum {min} is greater than maximum {max}"),
        });
    }
    for name in &spec.required {
        if !spec.properties.contains_key(name) {
            return Err(SchemaError::RequiredNotDeclared {
                name: name.clone(),
                path: path.to_owned(),
            });
        }
    }
    Ok(())
}

fn parse_types(value: &Value, path: &str) -> Result<Vec<JsonType>, SchemaError> {
    let names: Vec<&Value> = match value {
        Value::String(_) => vec![value],
        Value::Array(items) => items.iter().collect(),
        _ => {
            return Err(SchemaError::InvalidKeywordValue {
                keyword: "type",
                path: path.to_owned(),
                reason: "must be a string or an array of strings".to_owned(),
            });
        }
    };
    if names.is_empty() {
        return Err(SchemaError::InvalidKeywordValue {
            keyword: "type",
            path: path.to_owned(),
            reason: "must not be an empty array".to_owned(),
        });
    }
    let mut types = Vec::with_capacity(names.len());
    for name in names {
        let Some(name) = name.as_str() else {
            return Err(SchemaError::InvalidKeywordValue {
                keyword: "type",
                path: path.to_owned(),
                reason: "array members must be strings".to_owned(),
            });
        };
        let Some(parsed) = JsonType::from_name(name) else {
            return Err(SchemaError::InvalidKeywordValue {
                keyword: "type",
                path: path.to_owned(),
                reason: format!(
                    "{name:?} is not a JSON Schema type (object, array, string, number, integer, boolean, null)"
                ),
            });
        };
        if !types.contains(&parsed) {
            types.push(parsed);
        }
    }
    Ok(types)
}

fn parse_properties(
    value: &Value,
    path: &str,
    depth: usize,
) -> Result<BTreeMap<String, NodeSpec>, SchemaError> {
    let Value::Object(properties) = value else {
        return Err(SchemaError::InvalidKeywordValue {
            keyword: "properties",
            path: path.to_owned(),
            reason: "must be an object".to_owned(),
        });
    };
    let mut parsed = BTreeMap::new();
    for (name, subschema) in properties {
        if name.is_empty() || name.len() > MAX_PROPERTY_NAME_LEN {
            return Err(SchemaError::InvalidKeywordValue {
                keyword: "properties",
                path: path.to_owned(),
                reason: format!(
                    "property names must be 1..={MAX_PROPERTY_NAME_LEN} bytes, got {:?}",
                    name.chars().take(12).collect::<String>()
                ),
            });
        }
        let Value::Object(subschema) = subschema else {
            return Err(SchemaError::InvalidKeywordValue {
                keyword: "properties",
                path: path.to_owned(),
                reason: format!("the schema for {name:?} must be an object"),
            });
        };
        parsed.insert(
            name.clone(),
            parse_node(
                subschema,
                &format!("{path}.properties.{}", sanitise_key(name)),
                depth + 1,
            )?,
        );
    }
    Ok(parsed)
}

fn parse_required(value: &Value, path: &str) -> Result<Vec<String>, SchemaError> {
    let Value::Array(items) = value else {
        return Err(SchemaError::InvalidKeywordValue {
            keyword: "required",
            path: path.to_owned(),
            reason: "must be an array of property names".to_owned(),
        });
    };
    let mut required = Vec::with_capacity(items.len());
    for item in items {
        let Some(name) = item.as_str() else {
            return Err(SchemaError::InvalidKeywordValue {
                keyword: "required",
                path: path.to_owned(),
                reason: "array members must be strings".to_owned(),
            });
        };
        if !required.iter().any(|existing| existing == name) {
            required.push(name.to_owned());
        }
    }
    Ok(required)
}

fn parse_enum(value: &Value, path: &str) -> Result<Vec<Value>, SchemaError> {
    let Value::Array(items) = value else {
        return Err(SchemaError::InvalidKeywordValue {
            keyword: "enum",
            path: path.to_owned(),
            reason: "must be an array of allowed values".to_owned(),
        });
    };
    if items.is_empty() {
        return Err(SchemaError::InvalidKeywordValue {
            keyword: "enum",
            path: path.to_owned(),
            reason: "must not be empty: it would forbid every value".to_owned(),
        });
    }
    for item in items {
        if matches!(item, Value::Array(_) | Value::Object(_)) {
            return Err(SchemaError::InvalidKeywordValue {
                keyword: "enum",
                path: path.to_owned(),
                reason: "only scalar members (string, number, boolean, null) are supported"
                    .to_owned(),
            });
        }
    }
    Ok(items.clone())
}

fn parse_count(value: &Value, keyword: &'static str, path: &str) -> Result<usize, SchemaError> {
    let Some(number) = value.as_u64() else {
        return Err(SchemaError::InvalidKeywordValue {
            keyword,
            path: path.to_owned(),
            reason: "must be a non-negative integer".to_owned(),
        });
    };
    usize::try_from(number).map_err(|_| SchemaError::InvalidKeywordValue {
        keyword,
        path: path.to_owned(),
        reason: "value does not fit in a usize".to_owned(),
    })
}

fn parse_number(value: &Value, keyword: &'static str, path: &str) -> Result<f64, SchemaError> {
    value
        .as_f64()
        .ok_or_else(|| SchemaError::InvalidKeywordValue {
            keyword,
            path: path.to_owned(),
            reason: "must be a number".to_owned(),
        })
}

/// 用一个节点校验一个值。
fn validate_node(spec: &NodeSpec, value: &Value, path: &str) -> Result<(), SchemaViolation> {
    if !spec.types.is_empty() && !spec.types.iter().any(|t| t.matches(value)) {
        let expected = spec
            .types
            .iter()
            .map(|t| t.as_str())
            .collect::<Vec<_>>()
            .join(" or ");
        return Err(SchemaViolation::new(
            path,
            format!("expected {expected}, got {}", type_name_of(value)),
        ));
    }
    if !spec.enum_values.is_empty() && !spec.enum_values.iter().any(|allowed| allowed == value) {
        return Err(SchemaViolation::new(
            path,
            "value is not one of the allowed values",
        ));
    }
    match value {
        Value::String(text) => {
            let length = text.chars().count();
            if let Some(min) = spec.min_length
                && length < min
            {
                return Err(SchemaViolation::new(
                    path,
                    format!("expected at least {min} characters, got {length}"),
                ));
            }
            if let Some(max) = spec.max_length
                && length > max
            {
                return Err(SchemaViolation::new(
                    path,
                    format!("expected at most {max} characters, got {length}"),
                ));
            }
        }
        Value::Number(number) => {
            let Some(as_float) = number.as_f64() else {
                return Err(SchemaViolation::new(path, "number is out of range"));
            };
            if let Some(min) = spec.minimum
                && as_float < min
            {
                return Err(SchemaViolation::new(
                    path,
                    format!("expected at least {min}, got {as_float}"),
                ));
            }
            if let Some(max) = spec.maximum
                && as_float > max
            {
                return Err(SchemaViolation::new(
                    path,
                    format!("expected at most {max}, got {as_float}"),
                ));
            }
        }
        Value::Array(items) => {
            if let Some(items_schema) = &spec.items {
                for (index, item) in items.iter().enumerate() {
                    validate_node(items_schema, item, &format!("{path}[{index}]"))?;
                }
            }
        }
        Value::Object(entries) => {
            for name in &spec.required {
                if !entries.contains_key(name) {
                    return Err(SchemaViolation::new(
                        path,
                        format!("missing required property {}", sanitise_key(name)),
                    ));
                }
            }
            for (name, entry) in entries {
                match spec.properties.get(name) {
                    Some(subschema) => {
                        validate_node(subschema, entry, &format!("{path}.{}", sanitise_key(name)))?;
                    }
                    None if spec.deny_additional => {
                        return Err(SchemaViolation::new(
                            path,
                            format!(
                                "property {} is not declared and additionalProperties is false",
                                sanitise_key(name)
                            ),
                        ));
                    }
                    None => {}
                }
            }
        }
        Value::Bool(_) | Value::Null => {}
    }
    Ok(())
}

/// 值类型的 JSON 名称，用于违规提示信息。
fn type_name_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(number) if number.as_i64().is_some() || number.as_u64().is_some() => {
            "integer"
        }
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ECHO: &str = r#"{
        "type": "object",
        "properties": {
            "note": { "type": "string", "minLength": 1, "maxLength": 8 },
            "kind": { "type": "string", "enum": ["tree", "rock"] },
            "count": { "type": "integer", "minimum": 1, "maximum": 10 }
        },
        "required": ["note"],
        "additionalProperties": false
    }"#;

    fn value(text: &str) -> Value {
        serde_json::from_str(text).expect("test JSON")
    }

    #[test]
    fn a_valid_schema_parses_and_reports_its_root_shape() {
        let schema = Schema::parse(ECHO).expect("parses");
        assert_eq!(
            schema.root_fields().collect::<Vec<_>>(),
            ["count", "kind", "note"],
            "root fields are sorted"
        );
        assert!(schema.denies_additional_root_fields());
        schema
            .validate(&value(r#"{"note":"hi"}"#))
            .expect("minimal valid input");
        schema
            .validate(&value(r#"{"note":"hi","kind":"tree","count":10}"#))
            .expect("fully populated valid input");
    }

    #[test]
    fn missing_required_property_is_a_violation() {
        let schema = Schema::parse(ECHO).expect("parses");
        let violation = schema
            .validate(&value(r#"{"kind":"tree"}"#))
            .expect_err("note is required");
        assert_eq!(violation.path, "$");
        assert!(
            violation
                .summary()
                .contains("missing required property note"),
            "{violation}"
        );
    }

    #[test]
    fn undeclared_properties_are_rejected_when_additional_is_false() {
        let schema = Schema::parse(ECHO).expect("parses");
        let violation = schema
            .validate(&value(r#"{"note":"hi","smuggled":true}"#))
            .expect_err("undeclared property");
        assert!(violation.summary().contains("smuggled"), "{violation}");
        assert!(
            violation.summary().contains("additionalProperties"),
            "{violation}"
        );
    }

    #[test]
    fn wrong_types_and_bounds_are_reported_with_a_path() {
        let schema = Schema::parse(ECHO).expect("parses");

        let wrong_type = schema
            .validate(&value(r#"{"note":42}"#))
            .expect_err("note must be a string");
        assert_eq!(wrong_type.path, "$.note");
        assert!(
            wrong_type.summary().contains("expected string"),
            "{wrong_type}"
        );

        let too_long = schema
            .validate(&value(r#"{"note":"123456789"}"#))
            .expect_err("over maxLength");
        assert!(
            too_long.summary().contains("at most 8 characters"),
            "{too_long}"
        );

        let bad_enum = schema
            .validate(&value(r#"{"note":"hi","kind":"cloud"}"#))
            .expect_err("not in enum");
        assert!(bad_enum.summary().contains("allowed values"), "{bad_enum}");

        let below_minimum = schema
            .validate(&value(r#"{"note":"hi","count":0}"#))
            .expect_err("below minimum");
        assert!(
            below_minimum.summary().contains("at least 1"),
            "{below_minimum}"
        );

        let above_maximum = schema
            .validate(&value(r#"{"note":"hi","count":11}"#))
            .expect_err("above maximum");
        assert!(
            above_maximum.summary().contains("at most 10"),
            "{above_maximum}"
        );
    }

    #[test]
    fn integer_accepts_whole_floats_and_rejects_fractions() {
        let schema = Schema::parse(ECHO).expect("parses");
        schema
            .validate(&value(r#"{"note":"hi","count":3.0}"#))
            .expect("3.0 is a whole number");
        let violation = schema
            .validate(&value(r#"{"note":"hi","count":3.5}"#))
            .expect_err("3.5 is not an integer");
        assert!(violation.summary().contains("integer"), "{violation}");
    }

    #[test]
    fn arrays_and_nested_objects_are_validated_recursively() {
        let schema = Schema::parse(
            r#"{
                "type": "object",
                "properties": {
                    "tags": { "type": "array", "items": { "type": "string", "maxLength": 3 } },
                    "meta": {
                        "type": "object",
                        "properties": { "depth": { "type": "integer", "minimum": 0 } },
                        "required": ["depth"]
                    }
                }
            }"#,
        )
        .expect("parses");
        schema
            .validate(&value(r#"{"tags":["a","bb"],"meta":{"depth":0}}"#))
            .expect("valid nested input");

        let bad_item = schema
            .validate(&value(r#"{"tags":["a","bbbb"]}"#))
            .expect_err("item too long");
        assert_eq!(bad_item.path, "$.tags[1]");

        let bad_nested = schema
            .validate(&value(r#"{"meta":{}}"#))
            .expect_err("nested required missing");
        assert_eq!(bad_nested.path, "$.meta");

        let negative = schema
            .validate(&value(r#"{"meta":{"depth":-1}}"#))
            .expect_err("below nested minimum");
        assert_eq!(negative.path, "$.meta.depth");
    }

    #[test]
    fn schema_text_that_is_not_json_is_rejected() {
        let error = Schema::parse("not json").expect_err("must fail");
        assert!(matches!(error, SchemaError::NotJson { .. }), "{error}");
    }

    #[test]
    fn the_root_must_be_an_object_schema() {
        let not_object = Schema::parse(r#"["array"]"#).expect_err("root array");
        assert!(
            matches!(not_object, SchemaError::InvalidRoot { .. }),
            "{not_object}"
        );

        let untyped = Schema::parse(r#"{"properties":{}}"#).expect_err("no type");
        let SchemaError::InvalidRoot { reason, .. } = &untyped else {
            panic!("unexpected error: {untyped}");
        };
        assert!(reason.contains("object"), "{reason}");

        let wrong_type = Schema::parse(r#"{"type":"string"}"#).expect_err("string root");
        assert!(
            matches!(wrong_type, SchemaError::InvalidRoot { .. }),
            "{wrong_type}"
        );
    }

    #[test]
    fn unknown_keywords_are_rejected_rather_than_ignored() {
        let error = Schema::parse(r#"{"type":"object","propertyNames":{"pattern":"^a"}}"#)
            .expect_err("unsupported keyword");
        let SchemaError::UnknownKeyword { keyword, .. } = &error else {
            panic!("unexpected error: {error}");
        };
        assert_eq!(keyword, "propertyNames");
    }

    #[test]
    fn unknown_type_names_are_rejected_at_startup() {
        let error = Schema::parse(r#"{"type":"object","properties":{"x":{"type":"strin"}}}"#)
            .expect_err("typo in a type name");
        let SchemaError::InvalidKeywordValue {
            keyword, reason, ..
        } = &error
        else {
            panic!("unexpected error: {error}");
        };
        assert_eq!(*keyword, "type");
        assert!(reason.contains("strin"), "{reason}");
    }

    #[test]
    fn required_must_be_declared() {
        let error = Schema::parse(
            r#"{"type":"object","properties":{"a":{"type":"string"}},"required":["b"]}"#,
        )
        .expect_err("undeclared required property");
        let SchemaError::RequiredNotDeclared { name, .. } = &error else {
            panic!("unexpected error: {error}");
        };
        assert_eq!(name, "b");
    }

    #[test]
    fn incoherent_keyword_type_combinations_are_rejected() {
        for text in [
            r#"{"type":"object","properties":{"x":{"type":"integer","maxLength":3}}}"#,
            r#"{"type":"object","properties":{"x":{"type":"string","items":{"type":"string"}}}}"#,
            r#"{"type":"object","properties":{"x":{"type":"string","minimum":1}}}"#,
            r#"{"type":"object","properties":{"x":{"type":"string","minLength":5,"maxLength":2}}}"#,
            r#"{"type":"object","properties":{"x":{"type":"integer","minimum":5,"maximum":2}}}"#,
        ] {
            let error = Schema::parse(text).expect_err(text);
            assert!(
                matches!(error, SchemaError::InvalidKeywordValue { .. }),
                "{text} gave {error}"
            );
        }
    }

    #[test]
    fn additional_properties_must_be_a_boolean() {
        let error = Schema::parse(r#"{"type":"object","additionalProperties":{"type":"string"}}"#)
            .expect_err("schema-valued additionalProperties is unsupported");
        assert!(
            matches!(error, SchemaError::InvalidKeywordValue { .. }),
            "{error}"
        );
    }

    #[test]
    fn schemas_deeper_than_the_limit_are_rejected() {
        // 构造一个嵌套深度为 MAX_SCHEMA_DEPTH + 2 的对象 schema。
        let mut text = String::from(r#"{"type":"string"}"#);
        for _ in 0..MAX_SCHEMA_DEPTH + 2 {
            text = format!(r#"{{"type":"object","properties":{{"p":{text}}}}}"#);
        }
        let error = Schema::parse(&text).expect_err("too deep");
        assert!(matches!(error, SchemaError::TooDeep { .. }), "{error}");
    }

    #[test]
    fn an_unconstrained_subschema_accepts_any_value() {
        let schema =
            Schema::parse(r#"{"type":"object","properties":{"anything":{}}}"#).expect("parses");
        for input in ["null", "true", "1", "\"text\"", "[]", "{}"] {
            schema
                .validate(&value(&format!(r#"{{"anything":{input}}}"#)))
                .expect(input);
        }
    }

    #[test]
    fn annotation_keywords_are_tolerated_but_must_be_strings() {
        let schema = Schema::parse(
            r#"{"$schema":"https://json-schema.org/draft/2020-12/schema","title":"echo","description":"echoes","type":"object"}"#,
        )
        .expect("annotations are allowed");
        schema
            .validate(&value("{}"))
            .expect("no declared properties");
        let error =
            Schema::parse(r#"{"type":"object","title":7}"#).expect_err("title must be text");
        assert!(
            matches!(error, SchemaError::InvalidKeywordValue { .. }),
            "{error}"
        );
    }
}
