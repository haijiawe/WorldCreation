//! Anthropic Messages 适配器：第二个 [`ModelPort`] 实现。
//!
//! 由 `anthropic` 子代理负责（契约 §5）。冻结依据为
//! `jobs/JOB-0005-model-sidecar/contract.md` §4.8；此处复述其测量数据，
//! 是因为本提供方与本地 `llama-server` 的差异在于*契约*，
//! 而非实现细节：
//!
//! * 只有一个端点：`POST {base}/v1/messages`，携带 `x-api-key` 和
//!   `anthropic-version: 2023-06-01`（该提供方也接受
//!   `authorization: Bearer` 头，但我们有意不用它）。
//! * 请求体必须携带 `thinking: {"type":"disabled"}`。该开关是本提供方私有的：
//!   上游默认会启用隐藏的思维链，
//!   把整个 `max_tokens` 预算都花在它上面，然后返回 **HTTP 200，正文是
//!   空文本块且 `usage.output_tokens == 0`**（加开关前实测 20/20，
//!   加开关后 12/12 输出干净 JSON）。该字段绝不能进入 [`ModelRequest`]
//!   或 `llama-server` 的请求体：那个端点是 OpenAI 兼容的，
//!   那里出现未知字段要么被拒绝、要么被静默忽略——两者都是错的。
//! * 这种失败模式是*不可见的*，因此要显式判定：`200` 加上
//!   空（trim 后）文本**或** `output_tokens == 0` 会变成
//!   [`ModelError::EmptyCompletion`]，它不可重试。没有这项检查，
//!   AI 循环就会不断产出空 proposal，而所有门禁却一直
//!   显示绿灯——这是 bug 最危险的形态。
//! * 结构化输出在这个通道上不可靠：`tools` /
//!   `tool_choice` 以及 OpenAI 风格的 `response_format` 都返回了空。
//!   因此本适配器不发送任何工具定义，并忽略
//!   [`ModelRequest::json_schema`] 而不报错；严格校验仍留在
//!   `world-ai::proposal`，它本就把回复当作不可信输入。
//! * 字段容忍度，均为实测：`stop_reason` 在每条回复里都*缺失*
//!   （不是 `null`），错误正文没有顶层 `type` 且 `code` 为空，
//!   未知模型返回 **403**（不是 404），并且 `usage` 可能多带一个
//!   `billing_usage` 对象，必须忽略。
//!
//! 线上格式的映射放在四个纯函数里——[`build_body`]、
//! [`parse_messages_response`]、[`parse_error_body`] 和
//! [`error_for_status`]——这样格式就被离线测试固定住了。
//! socket 那半部分只涉及超时、取消，以及传输失败会变成哪种错误，
//! 与 [`crate::llama`] 完全一致。
//!
//! 机密：密钥只来自 [`API_KEY_ENV_VAR`]，别无他处。它
//! 绝不会存进日志行、错误消息、测试夹具或 `Debug` 转储
//! （见手写的 [`std::fmt::Debug`] 实现），并且配置的 URL 会在被记住之前剥掉
//! userinfo 和 query，因此我们产生的任何错误都不可能把
//! 凭证回显出去。

use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::llama::{DEFAULT_REQUEST_TIMEOUT_MS, wait_for_cancel};
use crate::port::{CancelToken, ModelPort};
use crate::types::{
    ChatRole, FinishReason, Latency, ModelError, ModelHealth, ModelRequest, ModelResponse, Usage,
};

/// 读取 API key 的环境变量。
///
/// 唯一的来源。它从不会被回显：不在错误里，不在健康详情里，
/// 不在 `Debug` 里，也不在测试夹具里。
pub const API_KEY_ENV_VAR: &str = "WORLDCREATION_MODEL_API_KEY";

/// 每个请求都必须携带的协议版本头。
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

/// 本提供方每个 [`ModelResponse::config_id`] 的前缀。
///
/// 契约写作 `config_id = "anthropic-messages@{base_url}"`，因此与
/// llama 适配器不同，模型不属于它的一部分：配置*就是*
/// 提供方，而模型通过 [`ModelResponse::model_id`] 传递。
pub const CONFIG_ID_PREFIX: &str = "anthropic-messages@";

/// `/health` 可以花多长时间，超过后即视为后端不可用。
///
/// 与 [`crate::llama::HEALTH_TIMEOUT_MS`] 的意图一致，但本适配器根本
/// 不探测网络（见 [`AnthropicMessagesPort::health`]）。
pub const HEALTH_TIMEOUT_MS: u64 = 2_000;

/// 每个请求的连接超时，这样即使单次调用期限很宽裕，
/// 死掉的主机也会失败。
const CONNECT_TIMEOUT_MS: u64 = 2_000;

/// 错误消息里最多回引多少字符的无关正文。
const DETAIL_LIMIT: usize = 240;

/// 由单个 Anthropic Messages 端点支撑的 [`ModelPort`]。
///
/// 构造永不失败也永不 panic：不可用的 base URL、
/// 无法构建的 HTTP 客户端或缺失的密钥都会被记住，并在每次调用时报告为
/// [`ModelError::Unavailable`] / [`ModelHealth::down`]，这样一处
/// 错误配置只会让 AI 降级，而不会让宿主崩溃——
/// 与 [`crate::llama::LlamaServerPort::new`] 契约相同。
#[derive(Clone)]
pub struct AnthropicMessagesPort {
    /// `{base}/v1/messages` 中的 `{base}`，不含凭证、query 或结尾
    /// 斜杠。本类型产生的每条消息都由这个字符串构建，所以它
    /// 只在这里被净化一次。
    base_url: String,
    /// 当请求的 `model` 为空时替换使用的模型名。
    default_model: String,
    /// 叠加在每个请求自身 `timeout_ms` 之上的上限。
    deadline_cap_ms: Option<u64>,
    /// 构造时从 [`API_KEY_ENV_VAR`] 读取的密钥（若有）。
    api_key: Option<String>,
    /// HTTP 客户端，或它无法被构建的原因。
    client: Result<reqwest::Client, String>,
    /// 当 base URL 不可用时，本端口为何完全无法通信。
    setup_error: Option<String>,
}

impl std::fmt::Debug for AnthropicMessagesPort {
    /// 手写实现，确保密钥永远不会被打印。
    ///
    /// `#[derive(Debug)]` 会把 `api_key: Some("sk-…")` 倾倒进任何日志行、
    /// panic 消息，或将来作者添加的 `dbg!` 里。只有密钥是否
    /// 存在是可观察的；其值被替换成一个标记。
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AnthropicMessagesPort")
            .field("base_url", &self.base_url)
            .field("default_model", &self.default_model)
            .field("deadline_cap_ms", &self.deadline_cap_ms)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("client", &self.client.as_ref().map(|_| "reqwest::Client"))
            .field("setup_error", &self.setup_error)
            .finish()
    }
}

impl AnthropicMessagesPort {
    /// 指向 `base_url`（例如 `https://api.example.com`）。
    ///
    /// 当请求的 [`ModelRequest::model`] 为空时使用 `default_model`；
    /// 否则请求中的模型原样透传。API key
    /// 从 [`API_KEY_ENV_VAR`] 读取，绝不来自参数：没有任何代码
    /// 路径会从配置文件、命令行或字面量接受密钥。
    pub fn new(base_url: impl Into<String>, default_model: impl Into<String>) -> Self {
        let raw = base_url.into();
        // 先净化：即使 URL 不可用，我们保留（并在错误里引用）的文本也
        // 绝不能携带 token 或 `user:password@`。
        let base_url = sanitize_base_url(&raw);
        let setup_error = validate_base_url(&base_url).err();
        Self {
            base_url,
            default_model: default_model.into(),
            deadline_cap_ms: None,
            api_key: api_key_from_env(),
            client: build_client(),
            setup_error,
        }
    }

    /// 在请求自身期限之上，把每次调用都限制在 `timeout_ms` 以内。
    ///
    /// 实际生效的期限是 `min(request.timeout_ms, timeout_ms)`；
    /// 两者中较小者永远胜出，所以这只会收紧、不会放宽（见
    /// [`crate::llama::LlamaServerPort::with_timeout`]）。
    pub fn with_timeout(mut self, timeout_ms: u64) -> Self {
        self.deadline_cap_ms = Some(timeout_ms);
        self
    }

    /// 本端口通信所用的 base URL，已剥除凭证和 query。
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// 当请求的 `model` 为空时使用的模型名。
    pub fn default_model(&self) -> &str {
        &self.default_model
    }

    /// 构造时是否在环境里找到了非空密钥。
    ///
    /// 暴露出来的永远只有这个布尔值：密钥本身没有访问器，
    /// 这是有意为之。
    pub fn has_api_key(&self) -> bool {
        self.api_key.is_some()
    }

    /// 实际施加到 `requested_ms` 上的期限，见 [`Self::with_timeout`]。
    fn effective_timeout_ms(&self, requested_ms: u64) -> u64 {
        let requested = if requested_ms == 0 {
            DEFAULT_REQUEST_TIMEOUT_MS
        } else {
            requested_ms
        };
        match self.deadline_cap_ms {
            Some(cap) => requested.min(cap),
            None => requested,
        }
    }

    /// 所有可能在碰到 socket 之前就拦住本端口的因素，集中在
    /// 一处，这样 `complete` 会报告第一个真实原因，而不是报超时。
    fn ready(&self) -> Result<(&reqwest::Client, &str), ModelError> {
        if let Some(why) = &self.setup_error {
            return Err(ModelError::Unavailable {
                detail: format!("{} is not usable: {why}", self.base_url),
            });
        }
        let client = self
            .client
            .as_ref()
            .map_err(|detail| ModelError::Unavailable {
                detail: format!(
                    "the HTTP client for {} could not be built: {detail}",
                    self.base_url
                ),
            })?;
        let key = self
            .api_key
            .as_deref()
            .ok_or_else(|| ModelError::Unavailable {
                detail: format!(
                    "no model API key is configured: set the {API_KEY_ENV_VAR} environment variable"
                ),
            })?;
        Ok((client, key))
    }

    /// 实际要放到线路上发送的、针对 `req` 的模型名。
    fn wire_model(&self, req: &ModelRequest) -> String {
        if req.model.trim().is_empty() {
            self.default_model.clone()
        } else {
            req.model.clone()
        }
    }
}

#[async_trait]
impl ModelPort for AnthropicMessagesPort {
    async fn complete(
        &self,
        req: ModelRequest,
        cancel: CancelToken,
    ) -> Result<ModelResponse, ModelError> {
        let (client, key) = self.ready()?;
        let model = self.wire_model(&req);
        let limit_ms = self.effective_timeout_ms(req.timeout_ms);

        // `build_body` 是纯函数、只读取请求，因此默认模型的
        // 替换在这里发生在副本上（与 llama 适配器形状相同）。
        let mut wire = req.clone();
        wire.model = model.clone();
        let body = build_body(&wire);

        let url = format!("{}/v1/messages", self.base_url);
        let started = Instant::now();

        // 把所有碰 socket 的操作（包括读取正文）都包进来，这样
        // 期限覆盖整个往返，而不只是连接。
        let call = async {
            let response = client
                .post(&url)
                .header("x-api-key", key)
                .header("anthropic-version", ANTHROPIC_VERSION)
                // `.json` 还会设置 `content-type: application/json`。
                .json(&body)
                .send()
                .await
                .map_err(|err| map_send_error(err, limit_ms))?;
            let status = response.status();
            let text = response
                .text()
                .await
                .map_err(|err| ModelError::BadResponse {
                    detail: format!("the reply body could not be read: {err}"),
                })?;
            if !status.is_success() {
                // 按契约，401/403/404/5xx 在这里都是 `Http`：未知
                // 模型在本提供方返回 403，绝不能把它猜成
                // 配置错误。
                return Err(error_for_status(status.as_u16(), &text));
            }
            let mut parsed = match parse_messages_response(&text) {
                Ok(parsed) => parsed,
                // “200 但为空”的判定由解析器做出，而它
                // 并不知道我们请求的是哪个模型；这里从
                // 请求里补上，正如成功路径所做的那样。
                Err(ModelError::EmptyCompletion {
                    model_id,
                    finish_reason,
                }) => {
                    return Err(ModelError::EmptyCompletion {
                        model_id: if model_id.is_empty() { model } else { model_id },
                        finish_reason,
                    });
                }
                Err(other) => return Err(other),
            };
            parsed.request_id = req.request_id.clone();
            // `model_id` 在回复指名了模型时取回复中的模型，否则取
            // 我们请求的那个。
            if parsed.model_id.is_empty() {
                parsed.model_id = model.clone();
            }
            parsed.config_id = format!("{CONFIG_ID_PREFIX}{}", self.base_url);
            // 非流式：没有单独的首 token 时刻，所以 ttft 就是
            // 拿到整条回复的时间（见 [`Latency::ttft_ms`]）。
            let total_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
            parsed.latency = Latency {
                enqueue_ms: 0,
                ttft_ms: total_ms,
                total_ms,
            };
            Ok(parsed)
        };

        // 用 `biased`，这样当两者在同一轮轮询同时就绪时，被取消的调用会
        // 报告为已取消，而绝不报告为模型生病。
        tokio::select! {
            biased;
            () = wait_for_cancel(&cancel) => Err(ModelError::Cancelled),
            outcome = tokio::time::timeout(Duration::from_millis(limit_ms), call) => match outcome {
                Ok(result) => result,
                Err(_) => Err(ModelError::Timeout { limit_ms }),
            },
        }
    }

    /// 一项*配置*检查，而非网络探测。
    ///
    /// 契约 §4.8 只定义一个端点 `POST /v1/messages`，
    /// 调用它来测活性会消耗 token（而且完全可能
    /// 返回空补全）。所以 `ready` 的意思是“本端口可用”：
    /// 可用的 base URL、可构建的客户端、密钥存在。它从不声称
    /// 端点已应答。`HEALTH_TIMEOUT_MS` 保留，是为了与
    /// llama 适配器的契约保持形状兼容，但这里什么都不等待。
    async fn health(&self) -> ModelHealth {
        if let Some(why) = &self.setup_error {
            return ModelHealth::down(format!("{} is not usable: {why}", self.base_url));
        }
        if let Err(detail) = &self.client {
            return ModelHealth::down(format!(
                "{}: the HTTP client could not be built: {detail}",
                self.base_url
            ));
        }
        if !self.has_api_key() {
            return ModelHealth::down(format!(
                "no model API key is configured: set the {API_KEY_ENV_VAR} environment variable"
            ));
        }
        ModelHealth {
            ready: true,
            model_id: Some(self.default_model.clone()).filter(|model| !model.trim().is_empty()),
            context_tokens: None,
            detail: format!(
                "anthropic-messages: configured for {} (configuration-only health, no probe endpoint in contract §4.8)",
                self.base_url
            ),
        }
    }
}

/// 为 `req` 构建 `POST /v1/messages` 的请求体。
///
/// 纯函数：无时钟、无 socket、无随机、无环境。属于调用方的字段
/// （`request_id`、`timeout_ms`、`priority`、`metadata`）
/// 有意不发送——它们是我们的记账，不是模型该管的事。
///
/// 映射关系，对照契约 §4.8：
///
/// * `system` 消息被提升到顶层 `system` 字符串，
///   以空行连接，因为 Messages 协议在
///   `messages` 里没有 `system` 角色。
/// * 其余每条消息都变成
///   `{"role":"user"|"assistant","content":[{"type":"text","text":…}]}`.
/// * `thinking: {"type":"disabled"}` 始终存在。见模块文档：它
///   是“可用回复”与“200 但空正文”的分界线。
/// * `temperature`/`top_p` 从千分数换算成协议要求的浮点数，
///   并夹紧到 `0..=1`（Anthropic 的范围；DTO 允许到
///   2.0 以适配 llama.cpp，否则一个 400 就会等着我们）。
/// * `json_schema` 会被**忽略且不报错**，
///   且从不发送 `tools`/`tool_choice`：结构化输出在这个通道上不可靠。
/// * `sampling.seed` 被忽略：Messages 协议没有 seed 字段。
pub fn build_body(req: &ModelRequest) -> Value {
    let mut system = String::new();
    let mut messages: Vec<Value> = Vec::new();

    for message in &req.messages {
        match message.role {
            ChatRole::System => {
                if !system.is_empty() {
                    system.push_str("\n\n");
                }
                system.push_str(&message.content);
            }
            ChatRole::User | ChatRole::Assistant => messages.push(json!({
                "role": message.role.as_str(),
                "content": [{ "type": "text", "text": message.content }],
            })),
        }
    }

    let mut body = json!({
        "model": req.model,
        "max_tokens": req.sampling.max_tokens,
        "messages": messages,
        // 提供方私有的开关。没有它，上游会把整个
        // `max_tokens` 预算花在隐藏的思维链上，并返回 200，
        // 正文是空文本块（实测 20/20）。绝不要把它加进共享的请求体：
        // `llama-server` 是 OpenAI 兼容的，会拒绝或忽略它。
        "thinking": { "type": "disabled" },
        "temperature": fixed_point(req.sampling.temperature_milli),
        "top_p": fixed_point(req.sampling.top_p_milli),
    });

    // 协议把缺失的 system prompt 表示为一个不存在的字段，而不是 `""`。
    if !system.trim().is_empty() {
        body["system"] = json!(system);
    }

    body
}

/// 解码一条 `POST /v1/messages` 回复，并对其作出判定。
///
/// [`ModelResponse`] 有两个字段属于调用方、而非正文，因此
/// 留给 [`AnthropicMessagesPort::complete`] 填：`request_id`（不在
/// 回复里）和 `config_id`（端点不在回复里）。`latency` 保持
/// 为零，因为本函数没有时钟。`model_id` 来自回复的
/// `model`（当它存在时）。
///
/// “空补全”的判定在这里做出，因为它是正文的属性：
/// `200` 加上空（trim 后）文本**或** `output_tokens == 0` 即为
/// [`ModelError::EmptyCompletion`]，当提供方给了原始 `stop_reason` 时
/// 一并携带。`model_id` 是回复的模型，可能为空——由调用方
/// 替换为请求的模型。
///
/// 容忍度，均已在真实端点上实测。缺失 `stop_reason` 不是
/// 错误，也永不 panic；`usage.billing_usage` 以及其他任何未知字段
/// 都被忽略；只有 `content[].text` 才是答案（`thinking` 块
/// 不会被粘贴进 proposal）。
pub fn parse_messages_response(body: &str) -> Result<ModelResponse, ModelError> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err(ModelError::BadResponse {
            detail: String::from("the reply body was empty"),
        });
    }
    let value: Value = serde_json::from_str(trimmed).map_err(|err| ModelError::BadResponse {
        detail: format!(
            "the reply body is not JSON ({err}): {}",
            truncate(trimmed, DETAIL_LIMIT)
        ),
    })?;

    // 200 却携带错误对象：传输没问题，但正文不是
    // 补全。引用提供方自己的消息——那才是有可操作价值的部分。
    if let Some(error) = value.get("error") {
        return Err(ModelError::BadResponse {
            detail: format!(
                "the server returned an error object: {}",
                error_message(error).unwrap_or_else(|| truncate(&error.to_string(), DETAIL_LIMIT))
            ),
        });
    }

    let content = value
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| ModelError::BadResponse {
            detail: format!(
                "the reply has no content array: {}",
                truncate(trimmed, DETAIL_LIMIT)
            ),
        })?;

    // 只有 text 块携带答案。其他任何东西（尤其是
    // `thinking` 块）都被忽略，而不会被拼进 proposal。
    let mut text = String::new();
    for block in content {
        if let Some(part) = block.get("text").and_then(Value::as_str) {
            text.push_str(part);
        }
    }

    // `usage` 可能多带一个 `billing_usage` 对象；未知字段
    // 从结构上就被忽略，只读取这两个名字。
    let usage = value.get("usage").map(|usage| Usage {
        prompt_tokens: token_count(usage.get("input_tokens")),
        completion_tokens: token_count(usage.get("output_tokens")),
    });

    let stop_reason = value.get("stop_reason").and_then(Value::as_str);
    let finish = match stop_reason {
        Some("end_turn" | "stop_sequence") => FinishReason::Stop,
        Some("max_tokens") => FinishReason::Length,
        // `tool_use` 不可达（不发送任何工具）；其他任何值都是我们
        // 未建模的值。两者都不是失败——见 `FinishReason::Unknown`。
        Some(_) => FinishReason::Unknown,
        // 这个网关在每条回复里都省略 `stop_reason`，所以这个分支是
        // 常规路径，而非异常路径。`Unknown` 正是表达这一点。
        None => FinishReason::Unknown,
    };

    let model_id = value
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let usage = usage.unwrap_or_default();
    if text.trim().is_empty() || usage.completion_tokens == 0 {
        return Err(ModelError::EmptyCompletion {
            model_id,
            finish_reason: stop_reason.map(str::to_string),
        });
    }

    Ok(ModelResponse {
        request_id: String::new(),
        text,
        usage,
        finish,
        model_id,
        config_id: String::new(),
        latency: Latency::default(),
    })
}

/// 由非 2xx 回复构建的 [`ModelError::Http`] 的 `detail`。
///
/// 契约 §4.8：取 `error.message`；当没有可用消息时，引用
/// 原始正文的前 240 个字符。绝不臆造解释——
/// 特别是未知模型的 403 仍是 403，并带上提供方的文本。
pub fn parse_error_body(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return String::from(
            "the server answered with an error status and an empty body; it sent no message",
        );
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed)
        && let Some(error) = value.get("error")
        && let Some(message) = error_message(error)
    {
        return truncate(&message, DETAIL_LIMIT);
    }
    truncate(trimmed, DETAIL_LIMIT)
}

/// 把非 2xx 回复映射到契约允许的变体。
///
/// 每个状态——400、401、403（未知模型，已实测）、404、429、5xx——都
/// 是 [`ModelError::Http`]。403 *不会*被重新猜测成配置错误：
/// 提供方决定某个 token 能访问什么，我们只如实报告。
pub fn error_for_status(status: u16, body: &str) -> ModelError {
    ModelError::Http {
        status,
        detail: parse_error_body(body),
    }
}

/// 从 [`API_KEY_ENV_VAR`] 读取密钥，做 trim，空串视为不存在。
///
/// 本 crate 中唯一的凭证来源。
pub fn api_key_from_env() -> Option<String> {
    std::env::var(API_KEY_ENV_VAR)
        .ok()
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
}

/// 错误对象的文本，当它有可用文本时。
///
/// 处理实践中见过的三种形态：`{"message":…}`（本提供方）、
/// 裸字符串（某些网关返回 `{"error":"…"}`），以及没有
/// message 的对象（调用方会退回到引用原始正文）。
fn error_message(error: &Value) -> Option<String> {
    error
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| error.as_str())
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .map(str::to_string)
}

/// 去除空白和结尾斜杠，这样 `{base}/v1/...` 不会出现重复斜杠。
fn normalize_base_url(raw: &str) -> String {
    raw.trim().trim_end_matches('/').to_string()
}

/// 从配置的 base URL 中剥除凭证、query 和 fragment。
///
/// 本端口记住的东西——因此也是它产生的每条错误消息和每个
/// `config_id`——都来自这里，所以在 query string 里传入的 token
/// 或 `user:password@` 前缀绝不可能被回显进日志。这里有意
/// 采用文本处理：它也必须能处理无法解析为 URL 的字符串，
/// 此时基于 `Url` 的重写什么也丢不掉，反而会把秘密留在原处。
fn sanitize_base_url(raw: &str) -> String {
    let mut text = normalize_base_url(raw);

    // Query 和 fragment：`?token=…` 绝不能残留进错误消息。
    if let Some(cut) = text.find(['?', '#']) {
        text.truncate(cut);
    }

    // Userinfo：丢弃 authority 组件中最后一个 `@` 之前的一切，
    // 且只在那里——路径段完全可能合法地含有 `@`。
    if let Some(scheme_end) = text.find("://") {
        let authority_start = scheme_end + 3;
        let authority_end = text[authority_start..]
            .find('/')
            .map_or(text.len(), |offset| authority_start + offset);
        if let Some(at) = text[authority_start..authority_end].rfind('@') {
            text.replace_range(authority_start..authority_start + at + 1, "");
        }
    }

    text.trim_end_matches('/').to_string()
}

/// 拒绝任何 HTTP 客户端都用不了的 base URL。
///
/// 消息有意不含 URL：仅凭原因就是可安全打印的，
/// 调用方会在它前面加上已净化的 base URL。
fn validate_base_url(raw: &str) -> Result<(), String> {
    if raw.trim().is_empty() {
        return Err(String::from("the base URL is empty"));
    }
    let parsed = reqwest::Url::parse(raw.trim())
        .map_err(|err| format!("the base URL does not parse as a URL ({err})"))?;
    match parsed.scheme() {
        "http" | "https" => Ok(()),
        other => Err(format!(
            "unsupported scheme {other}, expected http or https"
        )),
    }
}

/// 构建本端口使用的唯一 HTTP 客户端。
///
/// 失败被存下来，而不是 panic：按契约 `new` 不会失败，
/// 一个构建不了 TLS 后端的宿主应当失去 AI，而不是崩溃。本 crate 编译
/// `reqwest` with `rustls-tls`（webpki 根证书），所以 `https` base URL 不需要
/// 系统证书库——哪些测过、哪些没测过见 README。
fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(CONNECT_TIMEOUT_MS))
        .build()
        .map_err(|err| err.to_string())
}

/// 把 `reqwest` 失败转换成能描述它的那个变体。
fn map_send_error(err: reqwest::Error, limit_ms: u64) -> ModelError {
    if err.is_connect() {
        // 包含连接超时：没有东西在监听，这属于
        // “不可用”，而不是“这个请求太慢”。
        ModelError::Unavailable {
            detail: format!("could not connect to the model server: {err}"),
        }
    } else if err.is_timeout() {
        ModelError::Timeout { limit_ms }
    } else if err.is_body() || err.is_decode() {
        ModelError::BadResponse {
            detail: err.to_string(),
        }
    } else if err.is_request() {
        ModelError::BadResponse {
            detail: format!("the model server rejected the request: {err}"),
        }
    } else {
        ModelError::Unavailable {
            detail: err.to_string(),
        }
    }
}

/// 定点千分数 → 协议期望的浮点数，夹紧到 `0..=1`。
///
/// Anthropic 会拒绝大于 1 的 `temperature`/`top_p`，而 DTO 允许到
/// 2000 千分数，因为 llama.cpp 接受那个范围。夹紧能让贪婪请求保持贪婪，
/// 并且绝不会把整个 tick 变成一个 400。
fn fixed_point(milli: i32) -> f64 {
    (f64::from(milli) / 1_000.0).clamp(0.0, 1.0)
}

/// 从可选 JSON 数字得到 `u32` token 计数，夹紧而非失败。
fn token_count(value: Option<&Value>) -> u32 {
    value
        .and_then(Value::as_u64)
        .map_or(0, |count| u32::try_from(count).unwrap_or(u32::MAX))
}

/// 最多引用无关正文的 `limit` 个字符，按字符边界截断，
/// 这样错误消息保持可读，巨大的正文也绝不会落进一行日志。
fn truncate(text: &str, limit: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= limit {
        return trimmed.to_string();
    }
    let mut cut: String = trimmed.chars().take(limit).collect();
    cut.push('…');
    cut
}
