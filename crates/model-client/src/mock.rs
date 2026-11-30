//! 真实模型的脚本化、确定性替身。
//!
//! 由 `model-port` 子代理负责（契约 §5）。
//!
//! `world-ai` 与 `app-api` 的测试不应依赖模型、socket 或时钟：
//! 它们需要的是「此刻正是这条回复」，然后是「接下来那次失败」。[`MockModelPort`]
//! 就是一个按调用顺序消费答案的队列。它见过的每个请求都会留存，
//! 因此测试事后可以断言都问了什么、按什么顺序问的
//! （[`MockModelPort::calls`]）。
//!
//! 除简单脚本化之外，还有两种行为值得注意：
//!
//! * 脚本耗尽时返回 [`ModelError::Unavailable`] 并附带说明原因，
//!   绝不 panic —— 队列被消费空是测试结束时的正常情况。
//! * [`MockStep::Pending`]（以及 [`MockModelPort::with_pending`]）用于模拟一个
//!   永不回答的模型。调用会停在取消令牌上，令牌触发时返回
//!   [`ModelError::Cancelled`]。这正是"卡住的模型不会拖住 tick"的固定装置：
//!   如果宿主的泵在 port 上阻塞，这一步会让测试挂起，而不是悄悄通过。
//!
//! Pending 路径需要一个带时间驱动的 Tokio 运行时（任何
//! `#[tokio::test]` 都具备），因为察觉取消意味着要等待它；
//! 本模块其余部分都不依赖时间。

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;

use crate::llama::wait_for_cancel;
use crate::port::{CancelToken, ModelPort};
use crate::types::{FinishReason, Latency, ModelError, ModelHealth, ModelRequest, ModelResponse};

/// [`MockModelPort::from_texts`] 作为作者上报的模型名。
pub const MOCK_MODEL_ID: &str = "mock-model";

/// [`MockModelPort::from_texts`] 上报的配置 id，形如 `<model>@<base>`，
/// 与真实适配器一致，从而让打印它的调用方也得到覆盖。
pub const MOCK_CONFIG_ID: &str = "mock-model@mock://local";

/// 一个脚本化步骤。
#[derive(Debug, Clone)]
pub enum MockStep {
    /// 立即以该结果作答（一次回复或一次脚本化的失败）。
    Reply(Result<ModelResponse, ModelError>),
    /// 永不回答：一直挂住调用直到取消令牌触发，然后返回
    /// [`ModelError::Cancelled`]。故意忽略请求的 `timeout_ms` ——
    /// 卡住的模型就是卡住了，不是慢。
    Pending,
}

/// 一个由队列驱动、既无网络也无时钟的 [`ModelPort`]。
#[derive(Debug)]
pub struct MockModelPort {
    /// 所有可变状态都放在同一把锁后面，好让 `&self` 的 trait 方法能工作。
    inner: Mutex<Inner>,
}

/// [`MockModelPort`] 的可变部分。
#[derive(Debug)]
struct Inner {
    /// 尚未发放的答案，按顺序排列。
    steps: VecDeque<MockStep>,
    /// `complete` 见过的每个请求，按顺序排列。
    calls: Vec<ModelRequest>,
    /// 置位后，无论 `steps` 如何，每次调用都会进入 pending
    /// （见 [`MockModelPort::with_pending`]）。
    always_pending: bool,
}

impl MockModelPort {
    /// 用一组结果来脚本化该 port，按调用顺序消费。
    ///
    /// 每个 `Ok` 回复若 `request_id` 为空，会用消费它的那个请求填入；
    /// 非空 id 保持原样，这样测试也能脚本化一条刻意不匹配的回复。
    pub fn new(responses: Vec<Result<ModelResponse, ModelError>>) -> Self {
        Self::with_steps(responses.into_iter().map(MockStep::Reply))
    }

    /// 用原始 [`MockStep`] 来脚本化该 port，从而能表达"然后它挂住"。
    pub fn with_steps(steps: impl IntoIterator<Item = MockStep>) -> Self {
        Self {
            inner: Mutex::new(Inner {
                steps: steps.into_iter().collect(),
                calls: Vec::new(),
                always_pending: false,
            }),
        }
    }

    /// 用纯文本回复脚本化该 port，每次调用一条。
    ///
    /// 回复为 [`FinishReason::Stop`]，用量与延迟均为零，作者为
    /// [`MOCK_MODEL_ID`]、配置为 [`MOCK_CONFIG_ID`]。
    pub fn from_texts(texts: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::with_steps(
            texts
                .into_iter()
                .map(|text| MockStep::Reply(Ok(text_response(text.into())))),
        )
    }

    /// 一个每次调用都会挂起直到被取消的 port。
    ///
    /// 这是 `app-api` 用的"模型永不回答"固定装置：卡住的 port
    /// 不得拖住 tick。与只被消费一次的单个 [`MockStep::Pending`] 条目不同，
    /// 它作用于该 port 见过的每一次调用。
    pub fn with_pending() -> Self {
        let port = Self::with_steps(std::iter::empty());
        port.lock().always_pending = true;
        port
    }

    /// 该 port 见过的每个请求，按调用顺序排列。
    ///
    /// 在发放答案*之前*就记录下来，因此仍处于 pending 的请求
    /// 已经会出现在这里 —— 测试正是借此证明宿主确实在放弃前问过。
    pub fn calls(&self) -> Vec<ModelRequest> {
        self.lock().calls.clone()
    }

    /// 还有多少条脚本化答案等待被消费。
    pub fn remaining(&self) -> usize {
        self.lock().steps.len()
    }

    /// 加锁访问状态，并能挺过中毒锁：一次测试调用中的 panic
    /// 不应让下一次调用也跟着 panic。
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[async_trait]
impl ModelPort for MockModelPort {
    async fn complete(
        &self,
        req: ModelRequest,
        cancel: CancelToken,
    ) -> Result<ModelResponse, ModelError> {
        let (step, seen) = {
            let mut inner = self.lock();
            inner.calls.push(req.clone());
            let seen = inner.calls.len();
            let step = if inner.always_pending {
                Some(MockStep::Pending)
            } else {
                inner.steps.pop_front()
            };
            (step, seen)
        };

        match step {
            None => Err(ModelError::Unavailable {
                detail: format!(
                    "the mock model script is exhausted after {seen} call(s); there is no scripted answer for request {}",
                    req.request_id
                ),
            }),
            Some(MockStep::Pending) => {
                wait_for_cancel(&cancel).await;
                Err(ModelError::Cancelled)
            }
            Some(MockStep::Reply(outcome)) => outcome.map(|mut response| {
                if response.request_id.is_empty() {
                    response.request_id = req.request_id.clone();
                }
                response
            }),
        }
    }

    async fn health(&self) -> ModelHealth {
        // 脚本化 port 始终是"在线"的：它的脚本并不代表模型的健康状态。
        ModelHealth {
            ready: true,
            model_id: Some(String::from(MOCK_MODEL_ID)),
            context_tokens: None,
            detail: String::from("mock model: scripted replies, no network"),
        }
    }
}

/// 按 [`MockModelPort::from_texts`] 的构造方式生成的一条纯文本回复。
fn text_response(text: String) -> ModelResponse {
    ModelResponse {
        request_id: String::new(),
        text,
        usage: Default::default(),
        finish: FinishReason::Stop,
        model_id: String::from(MOCK_MODEL_ID),
        config_id: String::from(MOCK_CONFIG_ID),
        latency: Latency::default(),
    }
}
