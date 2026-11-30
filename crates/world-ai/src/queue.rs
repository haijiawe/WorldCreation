//! 位于 sidecar 之前的有界、确定性闸门。
//!
//! # 本模块为何存在
//!
//! 模拟推进 tick 的速度远快于模型作答，因此「某个 being 想要一个
//! 决策」与「一条请求被发出」不可能是同一个事件。若没有唯一的角色掌管
//! 这个差异，进程要么淹没后端，要么在第一个缓慢的 tick 之后
//! 悄悄不再提问。本模块就是那个角色：它决定哪些请求被准入、哪些被丢弃以及
//! *为什么*，并保留运维者查看该决策所需的计数器。
//! # 边界
//! * 只管准入。队列不调用模型、不解析应答、也不构造
//!   proposal；`app-api` 用
//!   [`ContextView::to_request`](crate::context::ContextView::to_request) 与
//!   [`crate::proposal`] 驱动它，然后通过
//!   [`AiQueue::on_started`]、[`AiQueue::record_model_response`] 与
//!   [`AiQueue::on_failed`] 把结果报回来。
//! * 无时钟、无线程、无定时器。`plan_tick` 由调用方传入
//!   tick 与世界日来推进；这使一次会话的重放产生相同的
//!   准入决策与相同的标识符。
//! * `last_latency_ms` 由后端在
//!   [`model_client::ModelResponse::latency`] 中*报告*，并原样复制到这里。本 crate
//!   从不测量流逝时间，因此该数字不会变成第二个、未言明的
//!   时钟。
//!
//! # 去重
//!
//! 一个键是 `(world, subject, kind)`。本 tick 已计划过、已
//! 入队、或已在飞行中的键，会以
//! [`QueueDropReason::DuplicateInFlight`] 丢弃：一个 being 至多只有一条待决
//! 决策，因此迟到的应答无法覆盖更新的意图，tick 的突发
//! 也无法让某个对象的请求预算翻倍。

use std::collections::BTreeMap;

use model_client::ModelResponse;
use thiserror::Error;
use world_domain::{EntityId, PROPOSAL_KIND_BEING_ACTION, Tick, WorldId};

use crate::context::ContextView;
use crate::status::AiStatusSnapshot;

/// 调用方从不排空时，保留多少条队列事件。
///
/// 慷慨的上界，而不是无界增长：忘记排空的宿主
/// 丢弃最旧的事件而不是无限增长，而计数器 ——
/// 审计决策所依据的正是它们 —— 仍然精确。
pub const MAX_RECORDED_EVENTS: usize = 4096;

/// 请求据以去重的身份。
///
/// `kind` 是普通字符串，好让队列永远不必依赖 proposal
/// 词汇表；本 crate 唯一会计划的种类是
/// [`PROPOSAL_KIND_BEING_ACTION`]，调用方应当传它。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestKey {
    /// 该请求所涉及的世界。
    pub world_id: WorldId,
    /// 该请求为其作决策的对象。
    pub subject_id: EntityId,
    /// 请求的是什么。proposal 种类标识符，绝不是自由文本。
    pub kind: String,
}

impl RequestKey {
    /// 构造一个去重键。
    #[must_use]
    pub fn new(world_id: WorldId, subject_id: EntityId, kind: impl Into<String>) -> Self {
        Self {
            world_id,
            subject_id,
            kind: kind.into(),
        }
    }

    /// 本 crate 所计划的 proposal 种类，作为约定俗成的键取值。
    #[must_use]
    pub fn being_action(world_id: WorldId, subject_id: EntityId) -> Self {
        Self::new(world_id, subject_id, PROPOSAL_KIND_BEING_ACTION)
    }
}

/// 队列已准入、可供 `app-api` 发送的一条请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedRequest {
    /// 该请求的用途，也是之后去重所用的键。
    pub key: RequestKey,
    /// 要放进 [`model_client::ModelRequest`] 的关联 id。
    ///
    /// 由键、tick 以及本队列已发出的请求数确定，因此
    /// 重放同一份计划会产生相同的 id。
    pub request_id: String,
}

/// 发生在一条请求身上的某个事件。
///
/// 通过 [`AiQueue::drain_events`] 按顺序上报。`Accepted`、`Rejected` 与
/// `Expired` 是 *proposal* 的结果，计入
/// [`AiCounters`] 而不是重复作为事件上报：proposal 入口已经记录了
/// 它们，在这里重复一条逐 proposal 的事件只会让最繁忙的通道
/// 流量翻倍，却不带来任何新信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiQueueEvent {
    /// 一条请求被准入，现已入队。
    Submitted {
        /// 提交的内容。
        key: RequestKey,
        /// 被准入请求的关联 id。
        request_id: String,
    },
    /// 一条请求未被准入。
    Dropped {
        /// 被拒绝的内容。
        key: RequestKey,
        /// 原因。
        reason: QueueDropReason,
    },
    /// 一条已入队的请求被交给传输层。
    Started {
        /// 该请求的关联 id。
        request_id: String,
    },
    /// 一条请求的往返结束，无论成功与否。
    Completed {
        /// 该请求的关联 id。
        request_id: String,
    },
    /// 一条请求在 proposal 被构造之前就失败了。
    Failed {
        /// 该请求的关联 id。
        request_id: String,
        /// 由调用方上报的稳定失败代码。
        code: String,
    },
}

impl AiQueueEvent {
    /// 供日志使用的稳定、可 grep 的代码。
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Submitted { .. } => "submitted",
            Self::Dropped { .. } => "dropped",
            Self::Started { .. } => "started",
            Self::Completed { .. } => "completed",
            Self::Failed { .. } => "failed",
        }
    }

    /// 该事件涉及的请求 id（若有）。
    ///
    /// `Dropped` 上报的是键：没有请求 id，因为该
    /// 请求从未被准入。
    #[must_use]
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Submitted { request_id, .. }
            | Self::Started { request_id }
            | Self::Completed { request_id }
            | Self::Failed { request_id, .. } => Some(request_id),
            Self::Dropped { .. } => None,
        }
    }
}

/// 一条请求为何未被准入。
///
/// 五个原因，各自独立可达，各有自己的计数器含义。
/// 它们就是「我们选择不去问」的全部词汇；说不出
/// 适用哪一个的调用方，还没有把决策做完。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QueueDropReason {
    /// 该对象已经有一条同种类的请求待决。
    DuplicateInFlight,
    /// 本 tick 的请求预算已用完。
    PerTickBudgetExhausted,
    /// 本世界日的请求预算已用完。
    WorldDayBudgetExhausted,
    /// 未完成的队列（已入队加飞行中）已达其深度上界。
    QueueFull,
    /// AI 已关闭。
    NotEnabled,
}

impl QueueDropReason {
    /// 每个原因，按其对新请求的检查顺序排列。
    pub const ALL: [Self; 5] = [
        Self::NotEnabled,
        Self::DuplicateInFlight,
        Self::QueueFull,
        Self::PerTickBudgetExhausted,
        Self::WorldDayBudgetExhausted,
    ];

    /// 供日志与计数器使用的稳定 snake_case 名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DuplicateInFlight => "duplicate_in_flight",
            Self::PerTickBudgetExhausted => "per_tick_budget_exhausted",
            Self::WorldDayBudgetExhausted => "world_day_budget_exhausted",
            Self::QueueFull => "queue_full",
            Self::NotEnabled => "not_enabled",
        }
    }
}

/// 准入限制。
///
/// 默认值取自契约：两条请求在飞行中、每 tick 八条、每世界
/// 日 240 条、深度 64、二十秒传输超时、六十 tick 的 proposal
/// 存活期。`enabled` 默认为 `false`，因此宿主必须显式开启。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct AiQueueSettings {
    /// AI 规划是否开启。
    pub enabled: bool,
    /// 传输层可以同时挂起多少条请求。
    ///
    /// 不是准入预算：它通过 [`AiQueue::can_start`] 暴露，好让
    /// 运行器停止从队列拉取，而不是丢弃预算已经
    /// 付过的工作。
    pub max_in_flight: u32,
    /// 每 tick 可准入多少条请求。
    pub max_requests_per_tick: u32,
    /// 每世界日可准入多少条请求。
    pub max_requests_per_world_day: u32,
    /// 同时可以有多少条请求处于入队或飞行状态。
    pub max_queue_depth: u32,
    /// 加在每条请求上的传输超时，单位为毫秒。
    pub request_timeout_ms: u64,
    /// 一个 proposal 保持有效的时长，单位为 tick。
    pub expiry_ticks: u32,
}

impl Default for AiQueueSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            max_in_flight: 2,
            max_requests_per_tick: 8,
            max_requests_per_world_day: 240,
            max_queue_depth: 64,
            request_timeout_ms: 20_000,
            expiry_ticks: crate::proposal::DEFAULT_EXPIRY_TICKS,
        }
    }
}

impl AiQueueSettings {
    /// 拒绝无法表达至少一条请求的设置。
    ///
    /// 深度、预算或超时为零不是策略，而是配置错误，
    /// 它看起来会与「模型挂了」一模一样。在这里失败 —— 即 AI 开启时 ——
    /// 把这个错误变成启动时一个具名的错误，而不是之后一条悄悄
    /// 死掉的通道。
    pub fn validate(&self) -> Result<(), AiQueueError> {
        let counters = [
            ("max_in_flight", self.max_in_flight),
            ("max_requests_per_tick", self.max_requests_per_tick),
            (
                "max_requests_per_world_day",
                self.max_requests_per_world_day,
            ),
            ("max_queue_depth", self.max_queue_depth),
        ];
        for (field, value) in counters {
            if value == 0 {
                return Err(AiQueueError::ZeroLimit { field });
            }
        }
        if self.request_timeout_ms == 0 {
            return Err(AiQueueError::ZeroLimit {
                field: "request_timeout_ms",
            });
        }
        if self.expiry_ticks == 0 {
            return Err(AiQueueError::ZeroLimit {
                field: "expiry_ticks",
            });
        }
        Ok(())
    }
}

/// 宿主上报的计数器快照。
///
/// `queued` 与 `in_flight` 是实时度量；其余自队列创建
/// 以来单调递增。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AiCounters {
    /// 已准入但尚未交给传输层的请求。
    pub queued: u32,
    /// 已交给传输层但尚未完成的请求。
    pub in_flight: u32,
    /// 模拟已接受的模型 proposal。
    pub accepted: u64,
    /// 模拟已拒绝的模型 proposal。
    pub rejected: u64,
    /// 到达时已经过期的模型 proposal。
    pub expired: u64,
    /// 本队列拒绝准入的请求数。
    pub dropped: u64,
    /// 最近一次响应由后端上报的总延迟，单位为
    /// 毫秒。在记录过响应之前为 `None`。
    pub last_latency_ms: Option<u32>,
}

/// 队列配置为何被拒绝。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AiQueueError {
    /// 某个必须为正的限制为零。
    #[error("`{field}` must be greater than zero")]
    ZeroLimit {
        /// 违规的字段。
        field: &'static str,
    },
}

/// 准入队列。
///
/// 构造不会失败 —— 一个禁用状态、默认配置的队列是合法的 —— 但
/// 启用一个队列会校验它的限制；见 [`AiQueue::set_enabled`]。
#[derive(Debug, Clone)]
pub struct AiQueue {
    settings: AiQueueSettings,
    queued: BTreeMap<String, RequestKey>,
    in_flight: BTreeMap<String, RequestKey>,
    counters: AiCounters,
    events: Vec<AiQueueEvent>,
    last_error: Option<String>,
    consecutive_failures: u32,
    tick: Tick,
    world_day: u32,
    planned_this_tick: u32,
    requests_this_world_day: u32,
    issued: u64,
}

impl AiQueue {
    /// 一个处于 [`Tick::ZERO`]、使用给定设置的队列。
    #[must_use]
    pub fn new(settings: AiQueueSettings) -> Self {
        Self {
            settings,
            queued: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            counters: AiCounters::default(),
            events: Vec::new(),
            last_error: None,
            consecutive_failures: 0,
            tick: Tick::ZERO,
            world_day: 0,
            planned_this_tick: 0,
            requests_this_world_day: 0,
            issued: 0,
        }
    }

    /// 当前生效的设置。
    #[must_use]
    pub fn settings(&self) -> &AiQueueSettings {
        &self.settings
    }

    /// 打开或关闭规划。
    ///
    /// 启用会校验设置：一个永远无法准入任何请求的队列是
    /// 配置错误，而不是一个恰好空闲但能工作的队列。
    /// 停用总是成功并保留计数器，因此运维者可以看到跨越开关的
    /// 历史。
    pub fn set_enabled(&mut self, enabled: bool) -> Result<(), AiQueueError> {
        if enabled && !self.settings.enabled {
            self.settings.validate()?;
        }
        self.settings.enabled = enabled;
        Ok(())
    }

    /// 传输层此刻是否应当再拉取一条请求。
    ///
    /// `max_in_flight` 放在这里而不是 [`Self::plan_tick`]：超过它
    /// 是等待的理由，而不是拒绝预算已经付过的
    /// 工作的理由。
    #[must_use]
    pub fn can_start(&self) -> bool {
        self.settings.enabled && (self.in_flight.len() as u32) < self.settings.max_in_flight
    }

    /// 判定该上下文在本 tick 是否成为一条请求。
    ///
    /// 至多返回一条请求：一个 being 每 tick 只被问一个问题。
    /// 这里的 `Vec` 是为了让宿主能把多个对象的计划收集进一条
    /// 流，而不必玩 `Option` 的把戏。
    ///
    /// 拒绝顺序是固定的 —— 已禁用、重复、深度、每 tick 预算、
    /// 每日预算 —— 因此相同输入总是报告相同的原因。世界日在
    /// 这里推进：跨日只重置每日预算，跨 tick 只重置
    /// 每 tick 预算，因此一个跳过若干天的重放
    /// 无法悄悄把 tick 预算重新充满。
    pub fn plan_tick(
        &mut self,
        ctx: &ContextView,
        kind: &str,
        world_day: u32,
    ) -> Vec<PlannedRequest> {
        self.observe_tick(ctx.tick, world_day);
        let key = RequestKey::new(ctx.world_id, ctx.subject.being_id, kind);

        if !self.settings.enabled {
            self.deny(key, QueueDropReason::NotEnabled);
            return Vec::new();
        }
        if self.contains_key(&key) {
            self.deny(key, QueueDropReason::DuplicateInFlight);
            return Vec::new();
        }
        let outstanding = self.queued.len() + self.in_flight.len();
        if outstanding >= self.settings.max_queue_depth as usize {
            self.deny(key, QueueDropReason::QueueFull);
            return Vec::new();
        }
        if self.planned_this_tick >= self.settings.max_requests_per_tick {
            self.deny(key, QueueDropReason::PerTickBudgetExhausted);
            return Vec::new();
        }
        if self.requests_this_world_day >= self.settings.max_requests_per_world_day {
            self.deny(key, QueueDropReason::WorldDayBudgetExhausted);
            return Vec::new();
        }

        let request_id = self.next_request_id(&key, ctx.tick);
        self.queued.insert(request_id.clone(), key.clone());
        self.planned_this_tick += 1;
        self.requests_this_world_day += 1;
        self.push_event(AiQueueEvent::Submitted {
            key: key.clone(),
            request_id: request_id.clone(),
        });
        vec![PlannedRequest { key, request_id }]
    }

    /// 把一条已计划的请求标记为已交给传输层。
    ///
    /// 未知 id 被忽略：一次重复的启动不得凭空造出请求或
    /// 抬高 `in_flight`。
    pub fn on_started(&mut self, request_id: &str) {
        if let Some(key) = self.queued.remove(request_id) {
            self.in_flight.insert(request_id.to_owned(), key);
            self.push_event(AiQueueEvent::Started {
                request_id: request_id.to_owned(),
            });
        }
    }

    /// 把一条请求标记为不再未完成，无论其结果如何。
    ///
    /// 清除失败连击：连击计的是*连续*失败，而一次
    /// 完成的往返正是 sidecar 又在说话的证据。
    pub fn on_finished(&mut self, request_id: &str) {
        let from_flight = self.in_flight.remove(request_id).is_some();
        let from_queue = self.queued.remove(request_id).is_some();
        if from_flight || from_queue {
            self.consecutive_failures = 0;
            self.push_event(AiQueueEvent::Completed {
                request_id: request_id.to_owned(),
            });
        }
    }

    /// 结束一条请求，并记录后端上报的延迟。
    ///
    /// 该延迟从 [`model_client::Latency::total_ms`] 原样复制，
    /// 也是 `last_latency_ms` 被设置的唯一途径 —— 本 crate 没有时钟可以
    /// 测量自己的延迟，而本地测得的数字会悄悄与后端的数字不符。
    pub fn record_model_response(&mut self, request_id: &str, response: &ModelResponse) {
        self.counters.last_latency_ms =
            Some(u32::try_from(response.latency.total_ms).unwrap_or(u32::MAX));
        self.on_finished(request_id);
    }

    /// 把一条请求标记为失败。
    ///
    /// 未知 id 也要记录：超时清扫之后到达的失败
    /// 仍是一个关于 sidecar 的事实，而错误文本正是运维者需要
    /// 看到的东西。`code` 是调用方给出的稳定字符串，绝不是格式化消息。
    pub fn on_failed(&mut self, request_id: &str, code: &str) {
        let _ = self.in_flight.remove(request_id);
        let _ = self.queued.remove(request_id);
        self.last_error = Some(code.to_owned());
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        self.push_event(AiQueueEvent::Failed {
            request_id: request_id.to_owned(),
            code: code.to_owned(),
        });
    }

    /// 计数一次模拟已接受的模型 proposal。
    pub fn record_accepted(&mut self) {
        self.counters.accepted = self.counters.accepted.saturating_add(1);
    }

    /// 计数一次模拟已拒绝的模型 proposal。
    pub fn record_rejected(&mut self) {
        self.counters.rejected = self.counters.rejected.saturating_add(1);
    }

    /// 计数一次到达时已过期的模型 proposal。
    pub fn record_expired(&mut self) {
        self.counters.expired = self.counters.expired.saturating_add(1);
    }

    /// 当前计数器。
    #[must_use]
    pub fn counters(&self) -> AiCounters {
        let mut counters = self.counters;
        counters.queued = u32::try_from(self.queued.len()).unwrap_or(u32::MAX);
        counters.in_flight = u32::try_from(self.in_flight.len()).unwrap_or(u32::MAX);
        counters
    }

    /// 最近的失败代码（若发生过）。
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// 自上次成功往返以来发生了多少次失败。
    #[must_use]
    pub fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }

    /// 至今记录的事件，最旧的在前。
    #[must_use]
    pub fn events(&self) -> &[AiQueueEvent] {
        &self.events
    }

    /// 取走已记录的事件，留下空缓冲区。
    pub fn drain_events(&mut self) -> Vec<AiQueueEvent> {
        std::mem::take(&mut self.events)
    }

    /// 宿主发布的 status 视图。
    #[must_use]
    pub fn snapshot(&self, model_id: Option<&str>) -> AiStatusSnapshot {
        AiStatusSnapshot::from_queue(
            &self.counters(),
            &self.settings,
            model_id,
            self.last_error.as_deref(),
            self.consecutive_failures,
        )
    }

    /// 推进预算所依据的逻辑 tick 与世界日。
    fn observe_tick(&mut self, tick: Tick, world_day: u32) {
        if tick != self.tick {
            self.tick = tick;
            self.planned_this_tick = 0;
        }
        if world_day != self.world_day {
            self.world_day = world_day;
            self.requests_this_world_day = 0;
        }
    }

    /// `key` 是否已经待决、已入队或已在飞行中。
    fn contains_key(&self, key: &RequestKey) -> bool {
        self.queued.values().any(|pending| pending == key)
            || self.in_flight.values().any(|pending| pending == key)
    }

    /// 拒绝一条请求并记录原因。
    fn deny(&mut self, key: RequestKey, reason: QueueDropReason) {
        self.counters.dropped = self.counters.dropped.saturating_add(1);
        self.push_event(AiQueueEvent::Dropped { key, reason });
    }

    /// 记录一个事件，缓冲区满时丢弃最旧的一条。
    fn push_event(&mut self, event: AiQueueEvent) {
        if self.events.len() >= MAX_RECORDED_EVENTS {
            self.events.remove(0);
        }
        self.events.push(event);
    }

    /// 为一条刚准入的请求铸造关联 id。
    fn next_request_id(&mut self, key: &RequestKey, tick: Tick) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"world-ai.request.v1");
        hasher.update(key.world_id.as_bytes());
        hasher.update(&key.subject_id.raw().to_be_bytes());
        hasher.update(key.kind.as_bytes());
        hasher.update(&tick.get().to_be_bytes());
        hasher.update(&self.issued.to_be_bytes());
        self.issued += 1;
        let hex = hasher.finalize().to_hex();
        format!("req-{}", &hex.as_str()[..24])
    }
}
