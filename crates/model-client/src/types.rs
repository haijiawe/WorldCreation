//! 所有模型调用方共享的线上类型。
//!
//! 这些类型由 `jobs/JOB-0005-model-sidecar/contract.md` §4.3 冻结：字段名与顺序
//! 是 `world-ai`、`app-api` 与本 crate 之间接缝的一部分。字段只能追加到末尾；
//! 绝不重命名已有字段。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 聊天消息中是谁在发言。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    /// 运营方的常驻指令。
    System,
    /// 世界在请求做出决策。
    User,
    /// 模型此前的一轮发言。
    Assistant,
}

impl ChatRole {
    /// 线上协议期望的小写名称。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

/// 一轮对话。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// 谁说的。
    pub role: ChatRole,
    /// 说了什么。提示词文本永远不是结构化的状态字段。
    pub content: String,
}

/// 采样参数，采用定点表示，因此这里没有任何可能漂移的浮点数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sampling {
    /// 温度，以千分之一为单位（0 = 贪心）。
    pub temperature_milli: i32,
    /// 核采样，以 1.0 的千分之一为单位。
    pub top_p_milli: i32,
    /// 生成 token 的硬上限。
    pub max_tokens: u32,
    /// 后端支持时使用的采样种子。
    pub seed: Option<u64>,
}

impl Sampling {
    /// 贪心、简短、可复现：仿真的合适默认值。
    pub const fn greedy(max_tokens: u32) -> Self {
        Self {
            temperature_milli: 0,
            top_p_milli: 1_000,
            max_tokens,
            seed: Some(0),
        }
    }
}

/// 回复必须满足的 JSON Schema，会透传给后端的语法约束解码器，
/// 而不是事后再做校验。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsonSchemaSpec {
    /// Schema 名称，部分后端会原样回显。
    pub name: String,
    /// Schema 本身。
    pub schema: serde_json::Value,
    /// 要求后端严格遵循该 schema。
    pub strict: bool,
}

/// 一次发往模型的请求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRequest {
    /// 调用方选定的 id；会被原样回显，以便把回复与计划对应起来。
    pub request_id: String,
    /// 要发送的模型名称（许多本地服务会忽略它）。
    pub model: String,
    /// 对话内容。
    pub messages: Vec<ChatMessage>,
    /// 采样参数。
    pub sampling: Sampling,
    /// 用于约束解码的可选 schema。
    pub json_schema: Option<JsonSchemaSpec>,
    /// 单次调用的截止时间。
    pub timeout_ms: u64,
    /// 调用方排队时，数值越小越先执行。
    pub priority: u8,
    /// 用于日志与审计的自由格式标签；绝不会发送给模型。
    pub metadata: BTreeMap<String, String>,
}

/// 后端上报的 token 统计。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// 提示词 token 数。
    pub prompt_tokens: u32,
    /// 生成的 token 数。
    pub completion_tokens: u32,
}

/// 生成为何停止。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    /// 自然停止，或语法判定对象已完整。
    Stop,
    /// 达到 `max_tokens` 上限。
    Length,
    /// 调用方取消了。
    Cancelled,
    /// 截止时间已过。
    Timeout,
    /// 后端上报了失败。
    Error,
    /// 后端没有上报我们所建模的原因，或上报了无法识别的原因。
    ///
    /// 这**不是**失败，调用方绝不能把它当作失败处理。之所以存在这一项，是因为我们实测的
    /// Anthropic Messages 网关在每条回复上都完全省略 `stop_reason`（`docs/` 在
    /// `.tmp/ai-probe/REPORT.md` 中记录了这次探测），因此若把“缺失”映射为
    /// [`Self::Error`]，就会让每一次成功的云端补全都看起来像后端错误。
    ///
    /// 应依据解析后的内容（非空文本、schema 合法）判断补全是否可用，绝不要只看这个字段。
    Unknown,
}

/// 墙钟时间花在了哪里。仅在 tick 路径之外测量。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Latency {
    /// 从提交到后端开始工作的耗时。
    pub enqueue_ms: u64,
    /// 首个 token 的耗时。
    pub ttft_ms: u64,
    /// 总耗时。
    pub total_ms: u64,
}

/// 一次成功的回复。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelResponse {
    /// 与 [`ModelRequest::request_id`] 对应。
    pub request_id: String,
    /// 生成的文本。对于结构化请求，这里是 JSON 文档。
    pub text: String,
    /// Token 统计。
    pub usage: Usage,
    /// 为何停止。
    pub finish: FinishReason,
    /// 实际作答的模型。
    pub model_id: String,
    /// 实际作答的配置：`<model>@<base_url>`。
    pub config_id: String,
    /// 各阶段耗时明细。
    pub latency: Latency,
}

/// 模型调用可能失败的各种情形，各带一个稳定代码，供 UI 分支判断。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ModelError {
    /// 没有任何服务在监听，或 sidecar 已崩溃。
    #[error("the model is unavailable: {detail}")]
    Unavailable {
        /// 我们看到的情况。
        detail: String,
    },
    /// 截止时间已过。
    #[error("the model did not answer within {limit_ms} ms")]
    Timeout {
        /// 被超出的截止时间。
        limit_ms: u64,
    },
    /// 调用方触发了取消 token。
    #[error("the model call was cancelled")]
    Cancelled,
    /// 传输正常，但响应体不符合协议承诺的内容。
    #[error("the model returned a malformed response: {detail}")]
    BadResponse {
        /// 出了什么问题。
        detail: String,
    },
    /// 回复能解析，但其内容违反了调用方要求的 schema。
    ///
    /// `model-client` 从不构造这一项：`response_format` 只是对结构化输出的*请求*，
    /// 服务端完全可以忽略它（llama.cpp 并未实现 `json_schema`，各种
    /// OpenAI 兼容网关也各有差异）。真正能判定“这份载荷并非我们所要”的地方，只有
    /// 拥有载荷 schema 的那一层——`world-ai` 的
    /// `proposal_from_response`：它在把解析出的 JSON 转成 proposal 之前，
    /// 会先按 `BEING_ACTION_SCHEMA_VERSION` 进行校验。该变体放在这里，是因为这个
    /// 失败要经由 `ModelError` 传回去。
    #[error("the model's answer violates the requested schema: {detail}")]
    SchemaViolation {
        /// 哪一部分失败。
        detail: String,
    },
    /// 后端以错误状态码作答。
    #[error("the model server answered {status}: {detail}")]
    Http {
        /// HTTP 状态码。
        status: u16,
        /// 响应体或原因。
        detail: String,
    },
    /// 本地 I/O 失败（套接字、进程、文件）。
    ///
    /// 可重试，且属于可用性故障：套接字错误或文件缺失
    /// 通常意味着 sidecar 正在重启，或其路径暂时不可见，
    /// 因此正确响应是“模型现在不工作”，而不是“这个
    /// 请求永远无法成功”。若把它声明为不可用但不可重试，
    /// 就会把调用方的状态机永久钉在 `Failing` 上。
    #[error("model I/O failed: {detail}")]
    Io {
        /// 失败的是什么。
        detail: String,
    },
    /// 传输返回了 `200 OK`，但响应体为空。
    ///
    /// 某些提供方（本 crate 对接的 Anthropic Messages 网关，见
    /// `anthropic.rs`）会返回一个*成功*的 HTTP 响应，但当上游的思维链
    /// 吃掉了全部预算时，其可见文本为空、`output_tokens` 为 `0`。
    /// 把这种情况当作成功是一个静默 bug：世界会继续基于空 proposal
    /// 推进，而所有门禁却依旧全绿。它永远不可重试——实测表明，
    /// 用同一请求重试会以同样方式失败。
    #[error(
        "the model {model_id} returned an empty completion (stop_reason: {finish_reason:?}): the reply carried no text or no output tokens"
    )]
    EmptyCompletion {
        /// 哪个模型什么都没返回。
        model_id: String,
        /// 提供方原始的 `stop_reason`（若其发送了）；许多提供方会省略它。
        finish_reason: Option<String>,
    },
}

impl ModelError {
    /// 稳定、可 grep 的代码。`last_error` 携带的就是这些。
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unavailable { .. } => "MODEL_UNAVAILABLE",
            Self::Timeout { .. } => "MODEL_TIMEOUT",
            Self::Cancelled => "MODEL_CANCELLED",
            Self::BadResponse { .. } => "MODEL_BAD_RESPONSE",
            Self::SchemaViolation { .. } => "MODEL_SCHEMA_VIOLATION",
            Self::Http { .. } => "MODEL_HTTP",
            Self::Io { .. } => "MODEL_IO",
            Self::EmptyCompletion { .. } => "MODEL_EMPTY_COMPLETION",
        }
    }

    /// 调用方是否可以用同一请求合理地重试。
    ///
    /// `complete` 自身从不重试：这个决定（以及退避）属于调用方，
    /// 唯有调用方知道 tick 预算。
    pub const fn is_retryable(&self) -> bool {
        match self {
            Self::Timeout { .. } | Self::Unavailable { .. } | Self::Io { .. } => true,
            Self::Http { status, .. } => *status >= 500 || *status == 429,
            Self::Cancelled
            | Self::BadResponse { .. }
            | Self::SchemaViolation { .. }
            | Self::EmptyCompletion { .. } => false,
        }
    }

    /// 这个失败是否意味着“模型现在不工作”，
    /// 而非“这个特定请求有问题”。
    pub const fn is_availability(&self) -> bool {
        matches!(
            self,
            Self::Unavailable { .. }
                | Self::Timeout { .. }
                | Self::Io { .. }
                | Self::Http { status: 503, .. }
        )
    }
}

/// 健康检查端点返回的内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelHealth {
    /// 后端当前是否能服务请求。
    pub ready: bool,
    /// 已加载的模型（后端给出时）。
    pub model_id: Option<String>,
    /// 上下文窗口（后端给出时）。
    pub context_tokens: Option<u32>,
    /// 人类可读的状态，始终填充。
    pub detail: String,
}

impl ModelHealth {
    /// 未在监听或未加载。
    pub fn down(detail: impl Into<String>) -> Self {
        Self {
            ready: false,
            model_id: None,
            context_tokens: None,
            detail: detail.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 这两个谓词构成一个三分划分，而不是两个各自独立的猜测。
    ///
    /// 催生这些测试的审计发现：`Io` 被声明为*可用但不可
    /// 重试*——这种组合会把调用方的状态机永久钉在 `failing` 上——
    /// 同时还发现 `is_retryable` 完全没有测试，因此什么都不会察觉。
    /// 下面这张表就是完整的决策，集中在一处。
    #[test]
    fn the_error_predicates_are_a_decided_table_not_a_guess() {
        let cases: &[(ModelError, bool, bool)] = &[
            (
                ModelError::Unavailable {
                    detail: "connection refused".to_owned(),
                },
                true,
                true,
            ),
            (ModelError::Timeout { limit_ms: 20_000 }, true, true),
            (ModelError::Cancelled, false, false),
            (
                ModelError::BadResponse {
                    detail: "not json".to_owned(),
                },
                false,
                false,
            ),
            (
                ModelError::SchemaViolation {
                    detail: "intent is not registered".to_owned(),
                },
                false,
                false,
            ),
            (
                ModelError::Http {
                    status: 500,
                    detail: "boom".to_owned(),
                },
                true,
                false,
            ),
            (
                ModelError::Http {
                    status: 429,
                    detail: "slow down".to_owned(),
                },
                true,
                false,
            ),
            (
                ModelError::Http {
                    status: 503,
                    detail: "unavailable".to_owned(),
                },
                true,
                true,
            ),
            (
                ModelError::Http {
                    status: 400,
                    detail: "bad request".to_owned(),
                },
                false,
                false,
            ),
            (
                ModelError::Io {
                    detail: "socket reset".to_owned(),
                },
                true,
                true,
            ),
            (
                ModelError::EmptyCompletion {
                    model_id: "some-model".to_owned(),
                    finish_reason: None,
                },
                false,
                false,
            ),
        ];
        for (error, retryable, availability) in cases {
            assert_eq!(error.is_retryable(), *retryable, "{error}");
            assert_eq!(error.is_availability(), *availability, "{error}");
        }
    }

    /// 每个变体都有自己的代码，这些代码就是稳定、可 grep 的表面。
    #[test]
    fn every_error_variant_has_a_distinct_code() {
        let codes = [
            ModelError::Unavailable {
                detail: String::new(),
            }
            .code(),
            ModelError::Timeout { limit_ms: 1 }.code(),
            ModelError::Cancelled.code(),
            ModelError::BadResponse {
                detail: String::new(),
            }
            .code(),
            ModelError::SchemaViolation {
                detail: String::new(),
            }
            .code(),
            ModelError::Http {
                status: 500,
                detail: String::new(),
            }
            .code(),
            ModelError::Io {
                detail: String::new(),
            }
            .code(),
            ModelError::EmptyCompletion {
                model_id: String::new(),
                finish_reason: None,
            }
            .code(),
        ];
        let mut sorted = codes.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), codes.len(), "codes must be unique: {codes:?}");
        for code in codes {
            assert!(
                code.starts_with("MODEL_"),
                "codes share a prefix so a log filter catches all of them: {code}"
            );
        }
    }
}
