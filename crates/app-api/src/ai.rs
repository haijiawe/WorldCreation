//! 异步 AI 层（§4.6、§4.7）。
//!
//! # 这里放什么，为什么
//!
//! `world-ai` 决定*问什么*以及*一个回答意味着什么*；它同步且无 IO。本模块是
//! 必须与模型后端通信、却从不让模拟等待的那部分，因此它恰好看管三样东西：
//!
//! - [`AiPump`]，每个 `Workspace` 的状态机：一个 [`world_ai::queue::AiQueue`]、
//!   所配置的模型，以及指向专用 AI 线程的句柄；
//! - [`AiStatusDto`]，UI 读取的冻结 §4.7.1 状态记录；
//! - [`AiPumpReport`]，一次 pump 做了什么，供宿主日志行与 tick 循环使用。
//!
//! # 唯一规则
//!
//! 这里绝不阻塞在模型上。[`AiPump::dispatch`] 只*发送*；[`AiPump::drain`]
//! 只 `try_recv`。整条 AI 路径中唯一的等待发生在 `runtime` 内部的专用
//! 线程上，那是模拟被允许忽略的线程。
//!
//! # 为什么计数器用字符串
//!
//! §4.7.1 规定四个 `u64` 计数器以十进制字符串跨线传输，而 `queued`/`in_flight`
//! 保持数字。这不是风格选择：Web 侧的 JSON 数字是 double，一个在 2^53 处悄悄
//! 舍入的生命周期计数器是没人能复现的支持工单。DTO 用 `to_string` 渲染它们，
//! UI 则以字符串保存。

pub mod pump;
mod runtime;

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use model_client::ModelPort;
use serde::Serialize;
use ts_rs::TS;
use world_ai::fallback::fallback_proposal;
use world_ai::narrative::{narrative_request, parse_narrative_reply};
use world_ai::proposal::{parse_reply_intent, proposal_from_response};
use world_ai::queue::{AiQueue, AiQueueSettings};
use world_domain::{PROPOSAL_KIND_BEING_ACTION, ProposalEnvelope, Tick};

use crate::error::{ApiError, ErrorCode};
use runtime::{AiEvent, AiThread};

pub use pump::{AiContext, Submission, submit_candidates};

/// 当一个请求连交给运行时都做不到时记录的错误码。
const MODEL_UNAVAILABLE_CODE: &str = "MODEL_UNAVAILABLE";

/// 由 tick 路径规划的请求携带最低优先级：人的显式提问
/// 必须始终胜过后台认知。
const PROPOSAL_PRIORITY: u8 = 0;

/// 冻结的 §4.7.1 状态记录。
///
/// 字段名、其大小写以及四个字符串计数器都是与 UI 的契约；
/// 见 `docs` §4.7.1 和 `packages/contracts`。允许新增字段，重命名或
/// 删除字段则是破坏性变更。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AiStatusDto {
    /// 玩家是否已开启 AI 提案。
    pub enabled: bool,
    /// 取值为 `disabled`、`no_model`、`ready`、`degraded`、`failing` 之一。
    ///
    /// 用 `String` 而非枚举，因为 UI 就是这样解码的（见
    /// `apps/studio/src/ai/modes.ts`）；这个封闭集合由
    /// [`world_ai::status::AiMode`] 强制，正是它产出该值。
    pub mode: String,
    /// 已被队列接纳但尚未交给传输层的请求。
    pub queued: u32,
    /// 当前正在等待模型回答的请求。
    pub in_flight: u32,
    /// 模拟已应用的模型提案，以十进制字符串表示。
    pub proposals_accepted: String,
    /// 模拟已拒绝的模型提案，以十进制字符串表示。
    pub proposals_rejected: String,
    /// 在其过期 tick 之后才到达的提案，以十进制字符串表示。
    pub proposals_expired: String,
    /// 队列拒绝规划的请求（满、超预算、重复），以十进制
    /// 字符串表示。
    pub requests_dropped: String,
    /// 模型侧上报的最后一个错误码（若有）。
    pub last_error: Option<String>,
    /// 所配置的模型 id（若已配置模型）。
    pub model_id: Option<String>,
    /// 最后一个已应答请求的耗时，按*模型侧*测量。
    ///
    /// 按 §4.7.1 为 `Option<u64>`。它是后端自己的延迟读数，绝不是在 tick 路径上取得的
    /// 挂钟测量：在 tick 路径上计时会让模拟变得不确定。
    ///
    /// 这里的 TypeScript 覆盖是刻意的：`ts-rs` 会把 `u64` 渲染成 `bigint`，但该字段
    /// 以 JSON *数字*跨线传输（serde_json 本就发出数字，而毫秒级延迟远低于 2^53）。
    /// 四个生命周期计数器保持十进制字符串，因为它们可能超过该上限；这个则不会。
    #[ts(type = "number | null")]
    pub last_latency_ms: Option<u64>,
}

/// 一次 [`crate::workspace::Workspace::pump_ai`] 调用做了什么。
///
/// 刻意不导出到 TypeScript：§4.7 裁决 B 规定 `submitted` 没有线上
/// 字段，UI 不得显示它。宿主改为记录它。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AiPumpReport {
    /// 本 tick 队列已规划的请求。
    pub planned: u32,
    /// 本 tick 抽干的模型回答，无论成功与否。
    pub completed: u32,
    /// 本 tick 模拟作出裁决的提案。
    pub submitted: u32,
    /// 模拟已应用的提案。
    pub accepted: u32,
    /// 模拟已拒绝的提案。
    pub rejected: u32,
    /// 到达时已过期的提案。
    pub expired: u32,
}

/// 一个已配置的模型后端。
///
/// 端口是共享的（`Arc`），因为 AI 线程把每次调用作为独立任务运行；
/// id 就是队列作为 `model_id` 上报、也是请求所寻址的对象。
#[derive(Clone)]
pub struct AiModel {
    model_id: String,
    port: Arc<dyn ModelPort>,
}

impl AiModel {
    /// 把端口包装在请求应当指明的模型 id 之下。
    pub fn new(model_id: impl Into<String>, port: Arc<dyn ModelPort>) -> Self {
        Self {
            model_id: model_id.into(),
            port,
        }
    }

    /// 请求所寻址的模型 id。
    #[must_use]
    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    /// 传输层。
    fn port(&self) -> Arc<dyn ModelPort> {
        Arc::clone(&self.port)
    }
}

impl fmt::Debug for AiModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiModel")
            .field("model_id", &self.model_id)
            .finish_non_exhaustive()
    }
}

/// 模型写下的一句话，正等待与它所佐证的信封配对。
///
/// 这段散文刻意保存在这里而不是放进 [`ProposalEnvelope`] 里：信封会被带入 `world-sim`，随它
/// 一起进入的文本会落进 `postcard(WorldState)` 并改变同一 seed 的 `state_hash`。配对通过
/// [`Self::proposal_id`] 完成，`world-ai` 会从上下文、请求 id 和意图确定性地推导出它，
/// 因此这种配对不可能悄悄把散文挂到另一个不同的决策上。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingNarrative {
    /// 这段文本所描述的提案。
    pub proposal_id: String,
    /// 散文文本，已通过 schema 校验和大小校验。
    pub text: String,
}

/// 单个工作区的异步那一半：队列、模型和 AI 线程的句柄。
///
/// 每个 [`crate::workspace::Workspace`] 创建一次，并由 `pump_ai` 每 tick 驱动一次。线程在这里、
/// 构造时启动，绝不在 tick 路径上启动：不能让一个 tick 为构建 runtime 付出代价。
pub struct AiPump {
    queue: AiQueue,
    model: Option<AiModel>,
    thread: Option<AiThread>,
    completed: Option<Receiver<AiEvent>>,
    startup_error: Option<String>,
    deferred: Vec<ProposalEnvelope>,
    narrative: bool,
    pending_narrative: Vec<PendingNarrative>,
}

impl Default for AiPump {
    fn default() -> Self {
        Self::new(AiQueueSettings::default())
    }
}

impl fmt::Debug for AiPump {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiPump")
            .field("queue", &self.queue.settings())
            .field("model", &self.model)
            .field("thread", &self.thread)
            .field("deferred", &self.deferred.len())
            .field("startup_error", &self.startup_error)
            .field("narrative", &self.narrative)
            .field("pending_narrative", &self.pending_narrative.len())
            .finish_non_exhaustive()
    }
}

impl AiPump {
    /// 构建 pump 并启动其 AI 线程。
    ///
    /// 无法构建 runtime 会让 pump 处于*降级但安全*的状态：模拟照常运行，`status` 照常应答，
    /// 而 `set_enabled(true)` 会报告该失败，而不是假装 AI 正常工作。
    #[must_use]
    pub fn new(settings: AiQueueSettings) -> Self {
        let mut pump = Self {
            queue: AiQueue::new(settings),
            model: None,
            thread: None,
            completed: None,
            startup_error: None,
            deferred: Vec::new(),
            narrative: false,
            pending_narrative: Vec::new(),
        };

        match AiThread::spawn() {
            Ok((thread, completed)) => {
                pump.thread = Some(thread);
                pump.completed = Some(completed);
            }
            Err(reason) => pump.startup_error = Some(reason),
        }

        pump
    }

    /// 冻结的状态记录。
    #[must_use]
    pub fn status(&self) -> AiStatusDto {
        let snapshot = self.queue.snapshot(self.model_id());
        AiStatusDto {
            enabled: snapshot.enabled,
            mode: snapshot.mode.as_str().to_owned(),
            queued: snapshot.queued,
            in_flight: snapshot.in_flight,
            proposals_accepted: snapshot.accepted.to_string(),
            proposals_rejected: snapshot.rejected.to_string(),
            proposals_expired: snapshot.expired.to_string(),
            requests_dropped: snapshot.dropped.to_string(),
            last_error: snapshot.last_error.clone(),
            model_id: snapshot.model_id.clone(),
            last_latency_ms: snapshot.last_latency_ms.map(u64::from),
        }
    }

    /// 开启或关闭规划。
    ///
    /// # 错误
    ///
    /// - 当 AI 线程根本无法启动时返回 `INTERNAL`：启用一个无法运行的层等于撒谎。
    /// - 当队列设置不可用（某个上限为零）时返回 `INVALID_ARGUMENT`。
    pub fn set_enabled(&mut self, enabled: bool) -> Result<AiStatusDto, ApiError> {
        if enabled && let Some(reason) = &self.startup_error {
            return Err(ApiError::new(
                ErrorCode::Internal,
                format!("the ai runtime is unavailable: {reason}"),
                "",
            ));
        }

        self.queue.set_enabled(enabled).map_err(|error| {
            ApiError::new(
                ErrorCode::InvalidArgument,
                format!("cannot set the ai queue enabled flag: {error}"),
                "",
            )
        })?;

        Ok(self.status())
    }

    /// 安装（或移除）模型后端。
    pub fn set_model(&mut self, model: Option<AiModel>) {
        self.model = model;
    }

    /// 替换队列上限，保留模型与线程。
    ///
    /// 上限来自应用设置，因此可在应用运行期间改变。计数器随新队列重新开始：它们描述的是当前
    /// 正在使用的队列，而不是被弃用的那个。仍在途的请求会被队列遗忘（它们的回答以未知 id
    /// 到达并被忽略），这正是为什么这是配置步骤，而不是 tick 路径做的事。
    ///
    /// # 错误
    ///
    /// 当某个上限为零时返回 [`crate::ErrorCode::InvalidArgument`]。
    pub fn reconfigure(&mut self, settings: AiQueueSettings) -> Result<AiStatusDto, ApiError> {
        settings.validate().map_err(|error| {
            ApiError::new(
                ErrorCode::InvalidArgument,
                format!("cannot configure the ai queue: {error}"),
                "",
            )
        })?;
        self.queue = AiQueue::new(settings);
        Ok(self.status())
    }

    /// 所配置的模型 id（若有）。
    #[must_use]
    pub fn model_id(&self) -> Option<&str> {
        self.model.as_ref().map(AiModel::model_id)
    }

    /// 规划是否已开启。
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.queue.settings().enabled
    }

    /// 一个 tick 是否真的能发送任何东西：已启用、有模型，且有存活线程。
    #[must_use]
    pub fn can_dispatch(&self) -> bool {
        self.is_enabled() && self.model.is_some() && self.thread.is_some()
    }

    /// 一个 tick 最多可为多少主体规划。
    #[must_use]
    pub fn max_contexts(&self) -> usize {
        usize::try_from(self.queue.settings().max_queue_depth).unwrap_or(0)
    }

    /// 取回上一个 tick 无法交给模拟的提案。
    ///
    /// 提案在被提交之前就已产出（可能作为兜底），因此在这两步之间结束的 tick 绝不能丢掉它。
    #[must_use]
    pub fn take_deferred(&mut self) -> Vec<ProposalEnvelope> {
        std::mem::take(&mut self.deferred)
    }

    /// 把提案放回，留待后续 tick。
    ///
    /// 用于世界线程本 tick 无法作答的情况：队列已把这些决策记录为完成，因此在此丢弃它们会
    /// 悄悄丢掉一个计数器已经计入的决策。
    pub fn defer(&mut self, candidates: Vec<ProposalEnvelope>) {
        self.deferred.extend(candidates);
    }

    /// 切换叙事模式：一次调用现在同时回答一个意图*和*一句话。
    ///
    /// 默认关闭，关闭即历史行为：提示词只索要意图，回复解析器是 [`parse_reply_intent`]，
    /// 也不开启任何旁路通道。这样能让每个已存在的世界和每个已存在的测试逐字节不变，并让额外
    /// 成本（更大的提示词、更大的回复、第二个数据库文件）成为玩家主动选择加入的东西，
    /// 而不是对旧存档的静默变更。
    pub fn set_narrative(&mut self, enabled: bool) {
        self.narrative = enabled;
    }

    /// 叙事模式是否开启。
    #[must_use]
    pub fn narrative(&self) -> bool {
        self.narrative
    }

    /// 取出本 tick 抽干的句子，用于与其信封配对。
    #[must_use]
    pub fn take_pending_narratives(&mut self) -> Vec<PendingNarrative> {
        std::mem::take(&mut self.pending_narrative)
    }

    /// 当信封本 tick 无法提交时，把句子放回。
    ///
    /// 与 [`Self::defer`] 对称：这对内容必须一起传递，否则后续 tick 会提交一个散文已被丢弃的
    /// 提案，或为一个从未提交的提案存储散文。
    pub fn restore_pending_narratives(&mut self, pending: Vec<PendingNarrative>) {
        self.pending_narrative.extend(pending);
    }

    /// 非阻塞地抽干已完成的模型调用，并把每一个转成提案。
    ///
    /// 这是模型回答变成提案的唯一场所。后端失败在这里不算错误：它会变成一个确定性的本地提案，
    /// 与拒绝规划时完全一样（§4.6）。原始错误码保留在队列上，因此 `last_error` 仍能说明
    /// 模型为何被跳过。
    ///
    /// 返回抽干了多少个回答。
    pub fn drain(&mut self, tick: Tick, candidates: &mut Vec<ProposalEnvelope>) -> u32 {
        // 先收集，再处理：接收端会不可变地借用 `self`，而处理一个回答现在可能触及 pump 中比队列
        // 更多的部分（叙事分支会暂存一句话）。抽干到一个 `Vec` 能让借用保持短暂，
        // 并让回答的顺序分毫不差。
        let mut events = Vec::new();
        if let Some(completed) = self.completed.as_ref() {
            while let Ok(event) = completed.try_recv() {
                events.push(event);
            }
        }

        let drained = u32::try_from(events.len()).unwrap_or(u32::MAX);
        for event in events {
            let view = event.context.view();
            match &event.result {
                Ok(response) => {
                    // 这里记录的延迟是后端自己的读数，这正是 §4.7.1 所要求的：
                    // tick 路径从不计时任何东西。
                    self.queue
                        .record_model_response(&event.request_id, response);
                    if self.narrative {
                        self.drain_narrative(
                            view,
                            response,
                            &event.request_id,
                            event.context.world_seed(),
                            tick,
                            candidates,
                        );
                        continue;
                    }
                    match parse_reply_intent(&response.text) {
                        Ok(intent) => match proposal_from_response(view, response, intent, tick) {
                            Ok(proposal) => candidates.push(proposal),
                            Err(error) => {
                                self.queue.on_failed(&event.request_id, error.code());
                                candidates.push(fallback_proposal(
                                    view,
                                    event.context.world_seed(),
                                    tick,
                                ));
                            }
                        },
                        Err(error) => {
                            self.queue.on_failed(&event.request_id, error.code());
                            candidates.push(fallback_proposal(
                                view,
                                event.context.world_seed(),
                                tick,
                            ));
                        }
                    }
                }
                Err(error) => {
                    self.queue.on_failed(&event.request_id, error.code());
                    candidates.push(fallback_proposal(view, event.context.world_seed(), tick));
                }
            }
        }

        drained
    }

    /// 把一个叙事回答变成一个提案外加其待配对句子。
    ///
    /// 拒绝是彻底的：既没有信封*也没有*散文，而确定性兜底让 tick 继续推进。这是刻意的——
    /// 一段散文不可用的回复来自一个没有遵循指令的模型，因此它的意图同样不值得信任，
    /// 而一个只被用到一半的回复日后将无从解释。
    fn drain_narrative(
        &mut self,
        view: &world_ai::context::ContextView,
        response: &model_client::ModelResponse,
        request_id: &str,
        world_seed: u64,
        tick: Tick,
        candidates: &mut Vec<ProposalEnvelope>,
    ) {
        let reply = match parse_narrative_reply(&response.text) {
            Ok(reply) => reply,
            Err(error) => {
                self.queue.on_failed(request_id, error.code());
                candidates.push(fallback_proposal(view, world_seed, tick));
                return;
            }
        };
        match proposal_from_response(view, response, reply.intent, tick) {
            Ok(proposal) => {
                // 在 push 之前暂存，好让两者永不脱节：信封和它的句子由同一个回复、
                // 在同一个步骤中产出。
                self.pending_narrative.push(PendingNarrative {
                    proposal_id: proposal.proposal_id().as_str().to_owned(),
                    text: reply.text,
                });
                candidates.push(proposal);
            }
            Err(error) => {
                self.queue.on_failed(request_id, error.code());
                candidates.push(fallback_proposal(view, world_seed, tick));
            }
        }
    }

    /// 为 `contexts` 规划请求并把它们交给 AI 线程。
    ///
    /// 从不阻塞也从不等待：发送是非阻塞的，拒绝规划的队列（满、超预算、重复）只是计一次丢弃。
    /// 返回规划了多少个请求。
    pub fn dispatch(&mut self, contexts: &[AiContext], tick: Tick, world_day: u32) -> u32 {
        let Some(model) = self.model.clone() else {
            return 0;
        };
        if !self.queue.settings().enabled {
            return 0;
        }
        let Some(thread) = self.thread.as_ref() else {
            return 0;
        };
        let timeout_ms = self.queue.settings().request_timeout_ms;

        let mut planned = 0;
        for context in contexts {
            // `can_start` 是在途预算；其余拒绝归 `plan_tick` 管。先检查它，
            // 正是为了避免一个已规划但未派发的请求永远滞留在队列里。
            if !self.queue.can_start() {
                break;
            }
            for request in
                self.queue
                    .plan_tick(context.view(), PROPOSAL_KIND_BEING_ACTION, world_day)
            {
                planned += 1;
                let model_request = if self.narrative {
                    narrative_request(
                        context.view(),
                        &request.request_id,
                        model.model_id(),
                        timeout_ms,
                        PROPOSAL_PRIORITY,
                    )
                } else {
                    context.view().to_request(
                        &request.request_id,
                        model.model_id(),
                        timeout_ms,
                        PROPOSAL_PRIORITY,
                    )
                };
                self.queue.on_started(&request.request_id);

                if !thread.complete(model.port(), model_request, context.clone(), timeout_ms) {
                    // 线程已消失：计入失败并在本地兜底，好让世界仍然推进。
                    self.queue
                        .on_failed(&request.request_id, MODEL_UNAVAILABLE_CODE);
                    self.deferred.push(fallback_proposal(
                        context.view(),
                        context.world_seed(),
                        tick,
                    ));
                }
            }
        }

        planned
    }

    /// 记录模拟对一个 tick 的提案所作出的裁决。
    pub fn record_outcomes(&mut self, submission: Submission) {
        for _ in 0..submission.accepted {
            self.queue.record_accepted();
        }
        for _ in 0..submission.rejected {
            self.queue.record_rejected();
        }
        for _ in 0..submission.expired {
            self.queue.record_expired();
        }
    }

    /// 停止 AI 线程。
    pub fn shutdown(&mut self) {
        if let Some(mut thread) = self.thread.take() {
            thread.shutdown();
        }
        self.completed = None;
    }
}

impl Drop for AiPump {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use model_client::Latency;
    use model_client::mock::MockModelPort;
    use world_ai::queue::AiQueueSettings;

    #[test]
    fn a_fresh_pump_is_disabled_with_no_model() {
        let pump = AiPump::new(AiQueueSettings::default());
        let status = pump.status();

        assert!(!status.enabled);
        assert_eq!(status.mode, "disabled");
        assert_eq!(status.queued, 0);
        assert_eq!(status.in_flight, 0);
        assert_eq!(status.proposals_accepted, "0");
        assert_eq!(status.proposals_rejected, "0");
        assert_eq!(status.proposals_expired, "0");
        assert_eq!(status.requests_dropped, "0");
        assert!(status.last_error.is_none());
        assert!(status.model_id.is_none());
        assert!(status.last_latency_ms.is_none());
    }

    #[test]
    fn enabling_without_a_model_reports_no_model() {
        let mut pump = AiPump::new(AiQueueSettings::default());
        let status = pump.set_enabled(true).expect("the queue accepts enabling");

        assert!(status.enabled);
        assert_eq!(
            status.mode, "no_model",
            "a switched-on queue without a model must not claim to be ready"
        );
        assert!(pump.set_enabled(false).is_ok());
    }

    #[test]
    fn counters_cross_the_wire_as_decimal_strings() {
        let mut pump = AiPump::new(AiQueueSettings::default());
        pump.record_outcomes(Submission {
            submitted: 6,
            accepted: 1,
            rejected: 2,
            expired: 3,
        });

        let status = pump.status();
        assert_eq!(status.proposals_accepted, "1");
        assert_eq!(status.proposals_rejected, "2");
        assert_eq!(status.proposals_expired, "3");
        assert_eq!(
            status.queued, 0_u32,
            "the queue fields stay numbers, not strings"
        );
        assert_eq!(status.in_flight, 0_u32);
    }

    #[test]
    fn a_backend_latency_reading_reaches_the_dto_as_a_u64() {
        let mut pump = AiPump::new(AiQueueSettings::default());
        // 像 drain 路径那样、通过队列自己的响应记录来驱动计数器，这样本测试
        // 固定的是加宽转换，而不是一个字面量。
        let response = model_client::ModelResponse {
            request_id: "req-0".to_string(),
            text: "{\"intent\":\"idle\"}".to_string(),
            usage: model_client::Usage {
                prompt_tokens: 1,
                completion_tokens: 1,
            },
            finish: model_client::FinishReason::Stop,
            model_id: "mock-model".to_string(),
            config_id: "mock-model@mock://local".to_string(),
            latency: Latency {
                enqueue_ms: 0,
                ttft_ms: 1,
                total_ms: 2_138,
            },
        };
        pump.queue.record_model_response("req-0", &response);

        assert_eq!(pump.status().last_latency_ms, Some(2_138_u64));
    }

    #[test]
    fn a_model_id_only_appears_once_a_model_is_installed() {
        let mut pump = AiPump::new(AiQueueSettings::default());
        assert!(pump.status().model_id.is_none());

        let port = Arc::new(MockModelPort::from_texts(["{\"intent\":\"idle\"}"]));
        pump.set_model(Some(AiModel::new("mock-model", port)));

        assert_eq!(pump.status().model_id.as_deref(), Some("mock-model"));
        assert_eq!(
            pump.status().mode,
            "disabled",
            "installing a model does not switch planning on"
        );
    }

    #[test]
    fn dispatch_does_nothing_when_disabled() {
        let mut pump = AiPump::new(AiQueueSettings::default());
        pump.set_model(Some(AiModel::new(
            "mock-model",
            Arc::new(MockModelPort::from_texts(["{\"intent\":\"idle\"}"])),
        )));

        assert_eq!(
            pump.dispatch(&[], Tick::new(10), 1),
            0,
            "a disabled queue plans nothing"
        );
        assert_eq!(pump.status().requests_dropped, "0");
        assert_eq!(pump.status().in_flight, 0);
    }

    #[test]
    fn an_empty_world_has_no_subjects_to_plan_for() {
        let contexts = AiContext::for_world(&world_sim::WorldState::default(), Tick::new(10), 8);
        assert!(
            contexts.is_empty(),
            "a world without beings must yield no model requests"
        );
    }
}
