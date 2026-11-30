//! 这是一个面向本地 `llama-server` 进程的 OpenAI 兼容适配器。
//!
//! 由 `model-port` 子代理负责维护（contract §5）。
//!
//! 端点恰有两个，由
//! `jobs/JOB-0005-model-sidecar/contract.md` §4.3 冻结：
//!
//! * `POST {base}/v1/chat/completions` —— 单次非流式补全。携带 `json_schema` 的
//!   [`ModelRequest`] 会按后端的
//!   `response_format: {"type":"json_schema","json_schema":{…}}` 发送，这样
//!   语法约束解码器会保证输出结构，而不是靠我们碰运气。
//! * `GET {base}/health` —— [`ModelPort::health`] 背后那个低成本存活探针。
//!
//! 线格式映射本身落在三个纯函数里，因此无需 socket 也能由测试固定住：
//! [`build_body`]、[`parse_chat_response`] 与 [`parse_health`]。socket 那一半只关心
//! *何时放弃*——deadline 与 cancel token 相互竞速，并有意产生不同的 [`ModelError`]
//! 变体——以及一次传输失败会*变成哪个*错误。
//!
//! `complete` 从不重试：是否重试由调用方决定，因为只有它知道
//! tick 预算（contract §4.3）。

use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::error::ConfigError;
use crate::port::{CancelToken, ModelPort};
use crate::types::{
    FinishReason, Latency, ModelError, ModelHealth, ModelRequest, ModelResponse, Usage,
};

/// 当请求携带 `timeout_ms == 0` 时采用的截止时间。
///
/// 零截止时间意味着“还没尝试就放弃”，这绝不是调用方想要的；
/// 这里采用与 contract §4.5 中队列默认值一致的值。
pub const DEFAULT_REQUEST_TIMEOUT_MS: u64 = 20_000;

/// 后端被判定为不可用之前，`/health` 最多可以花多长时间。
///
/// 故意设得很短：已死的端口绝不能把发起检查的 UI 线程挂住。
pub const HEALTH_TIMEOUT_MS: u64 = 2_000;

/// 每个请求的连接超时，这样即便单次调用的截止时间很宽松，
/// 死掉的端口也会失败。
const CONNECT_TIMEOUT_MS: u64 = 2_000;

/// 两次读取取消标志之间最短与最长的等待时间。
///
/// [`CancelToken`] 是一个没有 waker 的裸原子量（它在 `port.rs` 中被冻结），
/// 因此只能通过轮询来*观察*取消。1 → 8 ms 的退避
/// 让正常调用大约每 8 ms 唤醒一次，同时仍能及时察觉取消，
/// 又不会空转占满一个核心。
const CANCEL_POLL_MIN_MS: u64 = 1;
const CANCEL_POLL_MAX_MS: u64 = 8;

/// 错误信息中最多回引多少未经期望的响应体内容。
const DETAIL_LIMIT: usize = 240;

/// 由一个 `llama-server` HTTP 端点支撑的 [`ModelPort`]。
///
/// 构造永不失败、也永不 panic：错误的 base URL 或无法构建的
/// HTTP 客户端会被记录下来，并在每次调用时报告为
/// [`ModelError::Unavailable`] / [`ModelHealth::down`]，这样
/// 配置错误只会让 AI 降级，而不会让宿主崩溃。
/// 想立即发现错误请使用 [`LlamaServerPort::try_new`]。
#[derive(Debug, Clone)]
pub struct LlamaServerPort {
    /// `{base}/v1/chat/completions` 中的 `{base}`，不带尾部斜杠。
    base_url: String,
    /// 当请求的 `model` 为空时替换使用的模型名。
    default_model: String,
    /// 叠加在每个请求自身 `timeout_ms` 之上的上限。
    deadline_cap_ms: Option<u64>,
    /// HTTP 客户端，或者它无法被构建的原因。
    client: Result<reqwest::Client, String>,
}

impl LlamaServerPort {
    /// 指向 `base_url`（例如 `http://127.0.0.1:18080`）。
    ///
    /// 当请求的 [`ModelRequest::model`] 为空时使用 `default_model`；
    /// 否则原样透传请求自身的 model。
    pub fn new(base_url: impl Into<String>, default_model: impl Into<String>) -> Self {
        let base_url = normalize_base_url(&base_url.into());
        Self {
            base_url,
            default_model: default_model.into(),
            deadline_cap_ms: None,
            client: build_client(),
        }
    }

    /// 类似 [`LlamaServerPort::new`]，但会在一开始就拒绝不可用的 base URL。
    ///
    /// 供那些希望在启动时把错误配置记录一次、而不是在第一个 tick
    /// 才发现的宿主使用。
    pub fn try_new(
        base_url: impl Into<String>,
        default_model: impl Into<String>,
    ) -> Result<Self, ConfigError> {
        let raw = base_url.into();
        validate_base_url(&raw)?;
        Ok(Self::new(raw, default_model))
    }

    /// 在请求自身截止时间之上，把每次调用限制在 `timeout_ms` 以内。
    ///
    /// 生效的截止时间是 `min(request.timeout_ms, timeout_ms)`；两者中
    /// 较小者总是胜出，因此它只会收紧。请求截止时间为 `0`
    /// 表示“使用 [`DEFAULT_REQUEST_TIMEOUT_MS`]”再套上该上限，
    /// 所以 `with_timeout(0)` 是唯一能表达“立刻放弃”的方式。
    pub fn with_timeout(mut self, timeout_ms: u64) -> Self {
        self.deadline_cap_ms = Some(timeout_ms);
        self
    }

    /// 该 port 通信所用的 base URL，不带尾部斜杠。
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// 当请求的 `model` 为空时所使用的模型名。
    pub fn default_model(&self) -> &str {
        &self.default_model
    }

    /// 实际应用到 `requested_ms` 的截止时间，参见 [`Self::with_timeout`]。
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

    /// HTTP 客户端，或者导致无法通信的配置失败。
    fn client(&self) -> Result<&reqwest::Client, ModelError> {
        self.client
            .as_ref()
            .map_err(|detail| ModelError::Unavailable {
                detail: format!(
                    "the HTTP client for {} could not be built: {detail}",
                    self.base_url
                ),
            })
    }

    /// 实际发送到线路上、用于 `req` 的模型名。
    fn wire_model(&self, req: &ModelRequest) -> String {
        if req.model.trim().is_empty() {
            self.default_model.clone()
        } else {
            req.model.clone()
        }
    }
}

#[async_trait]
impl ModelPort for LlamaServerPort {
    async fn complete(
        &self,
        req: ModelRequest,
        cancel: CancelToken,
    ) -> Result<ModelResponse, ModelError> {
        let client = self.client()?;
        let model = self.wire_model(&req);
        let limit_ms = self.effective_timeout_ms(req.timeout_ms);

        // `build_body` 是纯函数且只接收请求，因此默认模型的
        // 替换在这里对副本进行。
        let mut wire = req.clone();
        wire.model = model.clone();
        let body = build_body(&wire);

        let url = format!("{}/v1/chat/completions", self.base_url);
        let started = Instant::now();

        // 所有与 socket 打交道的部分，包括读取响应体，
        // 都放进这里，好让截止时间覆盖整个交换过程，而不只是连接阶段。
        let call = async {
            let response = client
                .post(&url)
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
                return Err(ModelError::Http {
                    status: status.as_u16(),
                    detail: truncate(&text, DETAIL_LIMIT),
                });
            }
            let mut parsed = parse_chat_response(&text)?;
            parsed.request_id = req.request_id.clone();
            // `model_id` 取后端自称真正作答的那个模型；如果它
            // 没说，就用我们请求的模型作为诚实的兜底。
            if parsed.model_id.is_empty() {
                parsed.model_id = model.clone();
            }
            // `config_id` 标识我们所使用的配置：请求的模型
            // 加端点，依据 contract §4.3。
            parsed.config_id = format!("{model}@{}", self.base_url);
            // 非流式：不存在单独的首 token 时刻，所以
            // 首 token 时间就是整个响应所用的时间。参见
            // [`Latency::ttft_ms`]。
            let total_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
            parsed.latency = Latency {
                enqueue_ms: 0,
                ttft_ms: total_ms,
                total_ms,
            };
            Ok(parsed)
        };

        // 用 `biased` 让两者同时就绪时取消优先：
        // 被取消的调用绝不能报告成模型生病。
        tokio::select! {
            biased;
            () = wait_for_cancel(&cancel) => Err(ModelError::Cancelled),
            outcome = tokio::time::timeout(Duration::from_millis(limit_ms), call) => match outcome {
                Ok(result) => result,
                Err(_) => Err(ModelError::Timeout { limit_ms }),
            },
        }
    }

    async fn health(&self) -> ModelHealth {
        let client = match &self.client {
            Ok(client) => client,
            Err(detail) => {
                return ModelHealth::down(format!(
                    "{}: the HTTP client could not be built: {detail}",
                    self.base_url
                ));
            }
        };
        let url = format!("{}/health", self.base_url);
        let probe = async {
            let response = client
                .get(&url)
                .send()
                .await
                .map_err(|err| err.to_string())?;
            let status = response.status();
            let body = response.text().await.map_err(|err| err.to_string())?;
            Ok::<(u16, String), String>((status.as_u16(), body))
        };
        match tokio::time::timeout(Duration::from_millis(HEALTH_TIMEOUT_MS), probe).await {
            Err(_) => ModelHealth::down(format!(
                "{url} did not answer within {HEALTH_TIMEOUT_MS} ms"
            )),
            Ok(Err(detail)) => ModelHealth::down(format!("{url} is unreachable: {detail}")),
            Ok(Ok((status, body))) => {
                if (200..300).contains(&status) {
                    parse_health(&body)
                } else {
                    ModelHealth::down(format!(
                        "{url} answered {status}: {}",
                        truncate(&body, DETAIL_LIMIT)
                    ))
                }
            }
        }
    }
}

/// 等待直到 `cancel` 被触发。
///
/// 与 [`crate::mock::MockModelPort`] 共用，它的 “pending” 步骤同样需要
/// 在没有 socket 的情况下响应取消。[`CancelToken`] 没有 waker——它是
/// `port.rs` 中的冻结原子量——因此这里对它进行轮询，并配有带上限的退避。
///
/// 需要 Tokio 时间驱动；每个 `#[tokio::test]` 都自带一个。
pub(crate) async fn wait_for_cancel(cancel: &CancelToken) {
    let mut backoff = Duration::from_millis(CANCEL_POLL_MIN_MS);
    while !cancel.is_fired() {
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_millis(CANCEL_POLL_MAX_MS));
    }
}

/// 为 `req` 构建 `POST /v1/chat/completions` 的请求体。
///
/// 纯函数：没有时钟、没有 socket、没有随机性。属于调用方的字段
/// （`request_id`、`timeout_ms`、`priority`、`metadata`）故意*不*发送——
/// 它们是我们自己的记账，与模型无关。
///
/// 采样参数从定点数（千分之一）转换为协议所期望的浮点数，
/// 这是本 crate 唯一接触浮点数的地方。
pub fn build_body(req: &ModelRequest) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|message| json!({ "role": message.role.as_str(), "content": message.content }))
        .collect();

    let mut body = json!({
        "model": req.model,
        "messages": messages,
        "temperature": f64::from(req.sampling.temperature_milli) / 1_000.0,
        "top_p": f64::from(req.sampling.top_p_milli) / 1_000.0,
        "max_tokens": req.sampling.max_tokens,
        // v1 从不流式（contract §3）；显式声明可让响应保持完整一份。
        "stream": false,
    });

    if let Some(seed) = req.sampling.seed {
        body["seed"] = json!(seed);
    }

    if let Some(spec) = &req.json_schema {
        // 真实服务器所接受的确切结构，已针对
        // `llama-server` 0.4.1-dev 验证：它必须嵌套在 `json_schema` 下，
        // 而不能平铺进 `response_format`。
        body["response_format"] = json!({
            "type": "json_schema",
            "json_schema": {
                "name": spec.name,
                "schema": spec.schema,
                "strict": spec.strict,
            },
        });
    }

    body
}

/// 解码一条 `POST /v1/chat/completions` 响应。
///
/// 有三个字段无法在这里填充，因为它们属于调用方而不是响应体：
/// `request_id`（留空——它所属的请求不在响应中）、
/// `config_id`（留空——端点不在响应中）以及
/// `latency`（留零——本函数没有时钟）。
/// 这三个字段都由 [`LlamaServerPort::complete`] 填充。
///
/// 缺失的 `usage` 会置为零而不是报错：较旧的 LM Studio 构建会
/// 省略它，因为缺少记账信息就把一个正常的响应判为失败是不对的。
/// 无法识别的 `finish_reason` 会变成 [`FinishReason::Unknown`]：它绝不会
/// 被误当成干净停止，但也不是后端失败。由调用方
/// 依据解析出的内容来判断可用性。
pub fn parse_chat_response(body: &str) -> Result<ModelResponse, ModelError> {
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

    // 200 却带错误对象：传输没问题，只是响应体不是一条补全。
    // 回引服务器自己的消息，那才是有行动价值的部分。
    if let Some(error) = value.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| error.as_str().map(str::to_string))
            .unwrap_or_else(|| truncate(&error.to_string(), DETAIL_LIMIT));
        return Err(ModelError::BadResponse {
            detail: format!("the server returned an error object: {message}"),
        });
    }

    let choices = value
        .get("choices")
        .and_then(Value::as_array)
        .ok_or_else(|| ModelError::BadResponse {
            detail: format!(
                "the reply has no choices array: {}",
                truncate(trimmed, DETAIL_LIMIT)
            ),
        })?;
    let choice = choices.first().ok_or_else(|| ModelError::BadResponse {
        detail: String::from("the reply has an empty choices array"),
    })?;
    let message = choice
        .get("message")
        .filter(|message| message.is_object())
        .ok_or_else(|| ModelError::BadResponse {
            detail: String::from("the first choice has no message object"),
        })?;

    // 约束解码器可以合法地产生空字符串；在实际中 `null`
    // 的 content 表示的也是同一回事。两者都不算错误。
    let text = match message.get("content") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => {
            return Err(ModelError::BadResponse {
                detail: format!(
                    "message.content is not a string: {}",
                    truncate(&other.to_string(), DETAIL_LIMIT)
                ),
            });
        }
    };

    let finish = match choice.get("finish_reason").and_then(Value::as_str) {
        None | Some("stop") => FinishReason::Stop,
        Some("length") => FinishReason::Length,
        Some(_) => FinishReason::Unknown,
    };

    let usage = value
        .get("usage")
        .map(|usage| Usage {
            prompt_tokens: token_count(usage.get("prompt_tokens")),
            completion_tokens: token_count(usage.get("completion_tokens")),
        })
        .unwrap_or_default();

    let model_id = value
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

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

/// 判定一个 `GET /health` 响应体。
///
/// `{"status":"ok"}` 是唯一表示“就绪”的回答。其它任何情况——不同的
/// status、没有 status 的对象、非 JSON 的响应体——都会得到 `ready: false`，
/// 并把原因放进 `detail`，绝不 panic：这正是死掉的 sidecar 所走的路径。
pub fn parse_health(body: &str) -> ModelHealth {
    let trimmed = body.trim();
    let value: Value = match serde_json::from_str(trimmed) {
        Ok(value) => value,
        Err(err) => {
            return ModelHealth::down(format!(
                "the health body is not JSON ({err}): {}",
                truncate(trimmed, DETAIL_LIMIT)
            ));
        }
    };

    let model_id = value
        .get("model")
        .and_then(Value::as_str)
        .or_else(|| value.get("model_id").and_then(Value::as_str))
        .filter(|model| !model.trim().is_empty())
        .map(str::to_string);
    let context_tokens = value
        .get("n_ctx")
        .and_then(Value::as_u64)
        .or_else(|| value.get("context_tokens").and_then(Value::as_u64))
        .and_then(|tokens| u32::try_from(tokens).ok());

    match value.get("status").and_then(Value::as_str) {
        Some("ok") => ModelHealth {
            ready: true,
            model_id,
            context_tokens,
            detail: String::from("status=ok"),
        },
        Some(other) => ModelHealth {
            ready: false,
            model_id,
            context_tokens,
            detail: format!("the server reports status={other}"),
        },
        None => ModelHealth::down(format!(
            "the health body has no status field: {}",
            truncate(trimmed, DETAIL_LIMIT)
        )),
    }
}

/// 去掉空白和尾部斜杠，这样 `{base}/v1/...` 永远不会出现重复斜杠。
fn normalize_base_url(raw: &str) -> String {
    raw.trim().trim_end_matches('/').to_string()
}

/// 拒绝任何 HTTP 客户端都无法使用的 base URL。
fn validate_base_url(raw: &str) -> Result<(), ConfigError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ConfigError::BadUrl {
            url: String::new(),
            reason: String::from("the base URL is empty"),
        });
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|err| ConfigError::BadUrl {
        url: trimmed.to_string(),
        reason: err.to_string(),
    })?;
    match parsed.scheme() {
        "http" | "https" => Ok(()),
        other => Err(ConfigError::BadUrl {
            url: trimmed.to_string(),
            reason: format!("unsupported scheme {other}, expected http or https"),
        }),
    }
}

/// 构建该 port 所使用的唯一 HTTP 客户端。
///
/// 失败会被存储起来，而不是触发 panic：按契约 `new` 不会失败，
/// 而无法构建 TLS 后端的宿主应当失去 AI，而不是崩溃。
fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(CONNECT_TIMEOUT_MS))
        .build()
        .map_err(|err| err.to_string())
}

/// 把一个 `reqwest` 失败转换成最能描述它的那一个变体。
fn map_send_error(err: reqwest::Error, limit_ms: u64) -> ModelError {
    if err.is_connect() {
        // 包含 2 秒连接超时：没有任何东西在监听，这属于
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

/// 从可选的 JSON 数字得到 `u32` token 计数，进行裁剪钳制而不是失败。
fn token_count(value: Option<&Value>) -> u32 {
    value
        .and_then(Value::as_u64)
        .map_or(0, |count| u32::try_from(count).unwrap_or(u32::MAX))
}

/// 最多回引不想要的响应体中 `limit` 个字符，并落在字符边界上，这样
/// 错误信息保持可读，巨大的响应体也永远不会
/// 落进一行日志里。
fn truncate(text: &str, limit: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= limit {
        return trimmed.to_string();
    }
    let mut cut: String = trimmed.chars().take(limit).collect();
    cut.push('…');
    cut
}
