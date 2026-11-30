//! 对话与流式传输：会话状态机、增量日志与重连策略。
//!
//! # 本模块负责什么，不负责什么
//!
//! CAP-100 涵盖会话存储、流式 API 与聊天 UI。这些都无法放进一个 `io_free` 的 crate，
//! 因此本模块只承担其中属于*纯判断*的那部分：
//!
//! * **状态机** —— 哪些状态转移合法，以及保证 [`Conversation::cancel`] 从任意状态出发
//!   都能在有限步内到达终态，且每次调用都如此（取消是幂等的，而非尽力而为）；
//! * **增量日志** —— 序列号就是契约。一个流若重复了某条增量、跳过了某条、或乱序到达，
//!   都会以封闭错误码拒绝，而不是拼接起来蒙混过去；被接受的增量保持足够的顺序，以便精确重建文本；
//! * **恢复** —— [`Conversation::resume_from`] 回答“必须重发哪些增量”，供带着最后已确认序列号重连的
//!   客户端使用，而 [`Conversation::deliver`] 会对重发的增量去重；
//! * **重连策略** —— [`ReconnectPolicy`] 是从尝试次数到延迟与放弃决定的纯函数。
//!   它不读时钟：等待由调用方安排，因为时钟属于 IO，而本 crate 不允许任何 IO。
//!
//! 传输层（websocket 分帧、HTTP 流式传输、重连本身）是缺失的一层，
//! `jobs/JOB-0028-import-session-and-content/verification.md` 已如实记录为缺失。
//!
//! # 为什么增量日志用映射存储
//!
//! 增量存放在以序列号为键的 [`BTreeMap`] 中，因此重建部分文本是一次有序遍历，
//! 而不是按到达顺序回放。这使得 [`Conversation::rebuilt_partial_text`] 与元素到达的先后无关，
//! 也让“重复加乱序”的流产生与干净流一致的文本。

use core::fmt;
use std::collections::BTreeMap;

use crate::message::{AgentRole, ToolCall};

/// 允许的最长增量，单位为字节。
pub const MAX_DELTA_BYTES: usize = 8 * 1024;

/// 一个会话最多保留的增量条数。
pub const MAX_DELTAS: usize = 4096;

/// 一条 [`ChatMessage`] 最多可持有的分段数。
pub const MAX_PARTS_PER_MESSAGE: usize = 32;

/// 允许的最大退避倍数。
pub const MAX_BACKOFF_FACTOR: u32 = 16;

/// 策略允许的最大重连尝试次数。
pub const MAX_RECONNECT_ATTEMPTS: u32 = 32;

/// 会话在其生命周期中所处的位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConversationState {
    /// 已创建，尚未开始。
    Idle,
    /// 已开始，正在接受增量。
    Running,
    /// 已请求取消；本轮运行正在收尾。
    Cancelling,
    /// 已取消。终态。
    Cancelled,
    /// 已失败。终态。
    Failed,
    /// 正常结束。终态。
    Complete,
}

impl ConversationState {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 6] = [
        Self::Idle,
        Self::Running,
        Self::Cancelling,
        Self::Cancelled,
        Self::Failed,
        Self::Complete,
    ];

    /// 稳定的小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Cancelling => "cancelling",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
            Self::Complete => "complete",
        }
    }

    /// 该状态是否结束会话。
    ///
    /// 终态永不离开：不接受任何增量，也不适用任何状态转移。
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Cancelled | Self::Failed | Self::Complete)
    }
}

impl fmt::Display for ConversationState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 会话与流式传输失败的封闭集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChatErrorCode {
    /// 从当前状态出发，该转移不合法。
    InvalidTransition,
    /// 会话未在运行时收到了一条增量。
    NotRunning,
    /// 某条增量的序列号低于预期值。
    DeltaOutOfOrder,
    /// 某条增量的序列号高于预期值。
    DeltaGap,
    /// 某条增量的序列号已被接受，且文本相同。
    DeltaDuplicate,
    /// 某条增量的序列号已被接受，但文本不同。
    DeltaConflict,
    /// 某条增量大于 [`MAX_DELTA_BYTES`]。
    DeltaTooLarge,
    /// 会话已持有 [`MAX_DELTAS`] 条增量。
    TooManyDeltas,
    /// 确认回退了。
    AckOutOfOrder,
    /// 确认指向了一条尚未到达的增量。
    AckUnknownDelta,
    /// 消息已持有 [`MAX_PARTS_PER_MESSAGE`] 个分段。
    TooManyParts,
    /// 重连策略的参数超出范围。
    InvalidPolicy,
}

impl ChatErrorCode {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 12] = [
        Self::InvalidTransition,
        Self::NotRunning,
        Self::DeltaOutOfOrder,
        Self::DeltaGap,
        Self::DeltaDuplicate,
        Self::DeltaConflict,
        Self::DeltaTooLarge,
        Self::TooManyDeltas,
        Self::AckOutOfOrder,
        Self::AckUnknownDelta,
        Self::TooManyParts,
        Self::InvalidPolicy,
    ];

    /// 稳定的小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidTransition => "chat_invalid_transition",
            Self::NotRunning => "chat_not_running",
            Self::DeltaOutOfOrder => "chat_delta_out_of_order",
            Self::DeltaGap => "chat_delta_gap",
            Self::DeltaDuplicate => "chat_delta_duplicate",
            Self::DeltaConflict => "chat_delta_conflict",
            Self::DeltaTooLarge => "chat_delta_too_large",
            Self::TooManyDeltas => "chat_too_many_deltas",
            Self::AckOutOfOrder => "chat_ack_out_of_order",
            Self::AckUnknownDelta => "chat_ack_unknown_delta",
            Self::TooManyParts => "chat_too_many_parts",
            Self::InvalidPolicy => "chat_invalid_policy",
        }
    }
}

impl fmt::Display for ChatErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一次会话或流式传输失败，附带长度受限的详情。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatError {
    code: ChatErrorCode,
    detail: String,
}

impl ChatError {
    /// 保留的详情最大长度，单位为字节。
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// 构造一个错误，在字符边界上截断详情。
    #[must_use]
    pub fn new(code: ChatErrorCode, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        let detail = if detail.len() <= Self::MAX_DETAIL_BYTES {
            detail
        } else {
            let mut end = Self::MAX_DETAIL_BYTES.saturating_sub('…'.len_utf8());
            while !detail.is_char_boundary(end) {
                end = end.saturating_sub(1);
            }
            let mut shortened = detail;
            shortened.truncate(end);
            shortened.push('…');
            shortened
        };
        Self { code, detail }
    }

    /// 错误码。
    #[must_use]
    pub const fn code(&self) -> ChatErrorCode {
        self.code
    }

    /// 详情。
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for ChatError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for ChatError {}

/// [`Conversation::deliver`] 对一条增量做了什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeliveryOutcome {
    /// 该增量是新的，现已并入流中。
    Applied,
    /// 该增量与已存储的某条完全相同，没有任何改变。
    DuplicateIgnored,
}

impl DeliveryOutcome {
    /// 稳定的小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::DuplicateIgnored => "duplicate_ignored",
        }
    }
}

impl fmt::Display for DeliveryOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一段必须重发的连续增量序列区间。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResumeRange {
    /// 要重发的第一个序列号（含）。
    pub from: u64,
    /// 要重发的最后一个序列号（含）。
    pub to: u64,
}

impl ResumeRange {
    /// 该区间覆盖多少条增量。
    #[must_use]
    pub const fn len(&self) -> u64 {
        self.to.saturating_sub(self.from).saturating_add(1)
    }

    /// 区间是否为空（由 [`Conversation::resume_from`] 返回时永不为空，但这个检查让调用方保持完备）。
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.to < self.from
    }

    /// `seq` 是否落在区间内。
    #[must_use]
    pub const fn contains(&self, seq: u64) -> bool {
        seq >= self.from && seq <= self.to
    }
}

/// 一个会话的流式状态：目前已接受的增量，以及客户端已确认到何处。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conversation {
    state: Option<ConversationState>,
    deltas: BTreeMap<u64, String>,
    next_seq: u64,
    acked: Option<u64>,
    failure: Option<String>,
}

impl Conversation {
    /// 一个处于 [`ConversationState::Idle`] 的新会话。
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Some(ConversationState::Idle),
            deltas: BTreeMap::new(),
            next_seq: 0,
            acked: None,
            failure: None,
        }
    }

    /// 当前状态。
    #[must_use]
    pub fn state(&self) -> ConversationState {
        self.state.unwrap_or(ConversationState::Idle)
    }

    /// 会话是否已结束。
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        self.state().is_terminal()
    }

    /// 会话失败的原因（若失败过）。
    #[must_use]
    pub fn failure_reason(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// 会话当前所处的转移，以稳定字符串表示。
    #[must_use]
    pub fn state_str(&self) -> &'static str {
        self.state().as_str()
    }

    /// 从 [`ConversationState::Idle`] 转移到 [`ConversationState::Running`]。
    ///
    /// # Errors
    ///
    /// 从除 `Idle` 之外的任意状态返回 [`ChatErrorCode::InvalidTransition`]。
    pub fn start(&mut self) -> Result<(), ChatError> {
        if self.state() != ConversationState::Idle {
            return Err(ChatError::new(
                ChatErrorCode::InvalidTransition,
                format!("cannot start from {}", self.state_str()),
            ));
        }
        self.state = Some(ConversationState::Running);
        Ok(())
    }

    /// 请求一个运行中的会话取消：`Running`（或 `Idle`）变为 `Cancelling`。
    ///
    /// 这只是协作式的一半。会话真正结束的保证属于 [`Self::cancel`]，
    /// UI 的取消按钮应当调用它。
    ///
    /// # Errors
    ///
    /// 会话已处于终态时返回 [`ChatErrorCode::InvalidTransition`]。
    pub fn request_cancel(&mut self) -> Result<(), ChatError> {
        match self.state() {
            ConversationState::Idle | ConversationState::Running => {
                self.state = Some(ConversationState::Cancelling);
                Ok(())
            }
            ConversationState::Cancelling => Ok(()),
            ConversationState::Cancelled
            | ConversationState::Failed
            | ConversationState::Complete => Err(ChatError::new(
                ChatErrorCode::InvalidTransition,
                format!("cannot request cancel from {}", self.state_str()),
            )),
        }
    }

    /// 一步从任意状态取消。
    ///
    /// 本次调用执行了转移时返回 `true`，会话已是终态时返回 `false`——因此第二次调用是空操作，
    /// 但仍会报告“已不再是终态之前的状态”。从每个非终态都能到达终态，这正是测试通过
    /// 枚举 [`ConversationState::ALL`] 所断言的性质。
    pub fn cancel(&mut self) -> bool {
        if self.is_terminal() {
            return false;
        }
        self.state = Some(ConversationState::Cancelled);
        self.failure = None;
        true
    }

    /// 正常结束一个运行中的会话。
    ///
    /// # Errors
    ///
    /// 除非会话处于 [`ConversationState::Running`]，否则返回 [`ChatErrorCode::InvalidTransition`]。
    pub fn finish(&mut self) -> Result<(), ChatError> {
        if self.state() != ConversationState::Running {
            return Err(ChatError::new(
                ChatErrorCode::InvalidTransition,
                format!("cannot finish from {}", self.state_str()),
            ));
        }
        self.state = Some(ConversationState::Complete);
        Ok(())
    }

    /// 使会话失败，并记录原因。
    ///
    /// # Errors
    ///
    /// 会话已处于终态时返回 [`ChatErrorCode::InvalidTransition`]。
    pub fn fail(&mut self, reason: impl Into<String>) -> Result<(), ChatError> {
        if self.is_terminal() {
            return Err(ChatError::new(
                ChatErrorCode::InvalidTransition,
                format!("cannot fail from {}", self.state_str()),
            ));
        }
        self.state = Some(ConversationState::Failed);
        self.failure = Some(reason.into());
        Ok(())
    }

    /// 追加一条必须恰好是下一个预期序列号的增量。
    ///
    /// 有意从严：流式契约要求序列号从零开始连续，因此出现缺口意味着传输层的 bug，
    /// 调用方必须通过恢复来解决，而不是靠猜测。
    ///
    /// # Errors
    ///
    /// * 不在 [`ConversationState::Running`] 时返回 [`ChatErrorCode::NotRunning`]；
    /// * 超过 [`MAX_DELTA_BYTES`] 时返回 [`ChatErrorCode::DeltaTooLarge`]；
    /// * 超过 [`MAX_DELTAS`] 时返回 [`ChatErrorCode::TooManyDeltas`]；
    /// * `seq` 已被存储时返回 [`ChatErrorCode::DeltaDuplicate`]；
    /// * `seq` 低于预期序列号时返回 [`ChatErrorCode::DeltaOutOfOrder`]；
    /// * `seq` 高于预期序列号时返回 [`ChatErrorCode::DeltaGap`]。
    pub fn append_delta(&mut self, seq: u64, text: impl Into<String>) -> Result<(), ChatError> {
        let text = text.into();
        self.check_delta(seq, &text)?;
        self.deltas.insert(seq, text);
        self.next_seq = seq.saturating_add(1);
        Ok(())
    }

    /// 投递一条增量，容忍完全重复的情况。
    ///
    /// 重连的传输层会调用它：在 [`Self::resume_from`] 之后，客户端会重发服务器已有的增量，
    /// 这些增量必须被忽略，而不能当作重复处理。文本*不同*的重复则不被容忍——
    /// 那意味着两个不同的流，会返回 [`ChatErrorCode::DeltaConflict`]。
    ///
    /// # Errors
    ///
    /// 与 [`Self::append_delta`] 相同，只是重复的已存文本会返回
    /// [`DeliveryOutcome::DuplicateIgnored`] 而非错误。
    pub fn deliver(
        &mut self,
        seq: u64,
        text: impl Into<String>,
    ) -> Result<DeliveryOutcome, ChatError> {
        let text = text.into();
        if let Some(stored) = self.deltas.get(&seq) {
            if *stored == text {
                return Ok(DeliveryOutcome::DuplicateIgnored);
            }
            return Err(ChatError::new(
                ChatErrorCode::DeltaConflict,
                format!("seq {seq} arrived twice with different text"),
            ));
        }
        self.check_delta(seq, &text)?;
        self.deltas.insert(seq, text);
        self.next_seq = seq.saturating_add(1);
        Ok(DeliveryOutcome::Applied)
    }

    /// 校验一条增量但不存储它。
    fn check_delta(&self, seq: u64, text: &str) -> Result<(), ChatError> {
        if self.state() != ConversationState::Running {
            return Err(ChatError::new(
                ChatErrorCode::NotRunning,
                format!("delta {seq} arrived in {}", self.state_str()),
            ));
        }
        if text.len() > MAX_DELTA_BYTES {
            return Err(ChatError::new(
                ChatErrorCode::DeltaTooLarge,
                format!("{} bytes is over {MAX_DELTA_BYTES}", text.len()),
            ));
        }
        if self.deltas.len() >= MAX_DELTAS {
            return Err(ChatError::new(
                ChatErrorCode::TooManyDeltas,
                format!("already holding {MAX_DELTAS} deltas"),
            ));
        }
        if self.deltas.contains_key(&seq) {
            return Err(ChatError::new(
                ChatErrorCode::DeltaDuplicate,
                format!("seq {seq} is already stored"),
            ));
        }
        if seq < self.next_seq {
            return Err(ChatError::new(
                ChatErrorCode::DeltaOutOfOrder,
                format!("seq {seq} is below expected {}", self.next_seq),
            ));
        }
        if seq > self.next_seq {
            return Err(ChatError::new(
                ChatErrorCode::DeltaGap,
                format!("seq {seq} skips expected {}", self.next_seq),
            ));
        }
        Ok(())
    }

    /// 确认客户端已拥有直到 `seq` 的全部内容。
    ///
    /// # Errors
    ///
    /// * `seq` 尚未到达时返回 [`ChatErrorCode::AckUnknownDelta`]；
    /// * `seq` 低于此前已做出的确认时返回 [`ChatErrorCode::AckOutOfOrder`]。
    pub fn ack(&mut self, seq: u64) -> Result<(), ChatError> {
        if seq >= self.next_seq {
            return Err(ChatError::new(
                ChatErrorCode::AckUnknownDelta,
                format!("seq {seq} has not arrived"),
            ));
        }
        if let Some(previous) = self.acked
            && seq < previous
        {
            return Err(ChatError::new(
                ChatErrorCode::AckOutOfOrder,
                format!("ack {seq} is below {previous}"),
            ));
        }
        self.acked = Some(seq);
        Ok(())
    }

    /// 已确认的最高序列号（若有）。
    #[must_use]
    pub fn acked_seq(&self) -> Option<u64> {
        self.acked
    }

    /// 重连客户端必须重新接收的增量：`last_ack_seq` 之后的所有内容。
    ///
    /// 没有待发内容时返回 `None`。增量按序列号顺序作为一个连续区间重发——
    /// 已接受的集合在构造上就是连续的，因此无需命名任何空洞。
    #[must_use]
    pub fn resume_from(&self, last_ack_seq: u64) -> Option<ResumeRange> {
        let from = self
            .deltas
            .range((
                std::ops::Bound::Excluded(last_ack_seq),
                std::ops::Bound::Unbounded,
            ))
            .next()
            .map(|(seq, _)| *seq)?;
        let to = *self.deltas.keys().next_back()?;
        Some(ResumeRange { from, to })
    }

    /// 存储了多少条增量。
    #[must_use]
    pub fn delta_count(&self) -> usize {
        self.deltas.len()
    }

    /// [`Self::append_delta`] 接下来将接受的序列号。
    #[must_use]
    pub const fn expected_seq(&self) -> u64 {
        self.next_seq
    }

    /// 某条已存储增量的文本。
    #[must_use]
    pub fn delta(&self, seq: u64) -> Option<&str> {
        self.deltas.get(&seq).map(String::as_str)
    }

    /// 按序列号顺序拼接增量得到的文本。
    #[must_use]
    pub fn partial_text(&self) -> String {
        self.rebuilt_partial_text()
    }

    /// 从已存储的映射重建的文本，忽略到达顺序。
    ///
    /// 在构造上等于 [`Self::partial_text`]；保留这一对是为了让测试能断言：
    /// “重复加乱序”的流会收敛到与干净流相同的文本。
    #[must_use]
    pub fn rebuilt_partial_text(&self) -> String {
        let mut text = String::new();
        for part in self.deltas.values() {
            text.push_str(part);
        }
        text
    }
}

/// 纯重连退避：输入尝试次数，输出延迟与放弃决定。
///
/// 该策略不读时钟、不在任何地方休眠。宿主向 [`Self::backoff`] 询问并将等待自行安排，
/// 这使本 crate 保持无 IO，也让延迟序列在测试中可复现。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconnectPolicy {
    base_ticks: u64,
    factor: u32,
    max_ticks: u64,
    max_attempts: u32,
}

impl ReconnectPolicy {
    /// 构造一个策略。
    ///
    /// # Errors
    ///
    /// 当 `base_ticks` 为零、`factor` 超出 `2..=16`、`max_ticks` 低于 `base_ticks`，
    /// 或 `max_attempts` 超出 `1..=32` 时返回 [`ChatErrorCode::InvalidPolicy`]。
    pub fn new(
        base_ticks: u64,
        factor: u32,
        max_ticks: u64,
        max_attempts: u32,
    ) -> Result<Self, ChatError> {
        if base_ticks == 0 {
            return Err(ChatError::new(
                ChatErrorCode::InvalidPolicy,
                "base_ticks must be at least 1",
            ));
        }
        if !(2..=MAX_BACKOFF_FACTOR).contains(&factor) {
            return Err(ChatError::new(
                ChatErrorCode::InvalidPolicy,
                format!("factor {factor} is outside 2..={MAX_BACKOFF_FACTOR}"),
            ));
        }
        if max_ticks < base_ticks {
            return Err(ChatError::new(
                ChatErrorCode::InvalidPolicy,
                format!("max_ticks {max_ticks} is below base_ticks {base_ticks}"),
            ));
        }
        if !(1..=MAX_RECONNECT_ATTEMPTS).contains(&max_attempts) {
            return Err(ChatError::new(
                ChatErrorCode::InvalidPolicy,
                format!("max_attempts {max_attempts} is outside 1..={MAX_RECONNECT_ATTEMPTS}"),
            ));
        }
        Ok(Self {
            base_ticks,
            factor,
            max_ticks,
            max_attempts,
        })
    }

    /// 基础延迟。
    #[must_use]
    pub const fn base_ticks(&self) -> u64 {
        self.base_ticks
    }

    /// 倍数。
    #[must_use]
    pub const fn factor(&self) -> u32 {
        self.factor
    }

    /// 延迟上限。
    #[must_use]
    pub const fn max_ticks(&self) -> u64 {
        self.max_ticks
    }

    /// 尝试次数上限。
    #[must_use]
    pub const fn max_attempts(&self) -> u32 {
        self.max_attempts
    }

    /// `attempt`（从零开始）对应的延迟，封顶于 [`Self::max_ticks`]。
    ///
    /// 采用饱和乘法的指数增长，因此很大的尝试次数不会溢出成很短的延迟——
    /// 它会在上限处饱和并保持在那里。
    #[must_use]
    pub fn delay_ticks(&self, attempt: u32) -> u64 {
        let mut delay = self.base_ticks;
        let mut step = 0u32;
        while step < attempt {
            if delay >= self.max_ticks {
                return self.max_ticks;
            }
            delay = delay.saturating_mul(u64::from(self.factor));
            step = step.saturating_add(1);
        }
        delay.min(self.max_ticks)
    }

    /// `attempt` 是否为允许的最后一次尝试。
    #[must_use]
    pub const fn should_give_up(&self, attempt: u32) -> bool {
        attempt >= self.max_attempts
    }
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            base_ticks: 1,
            factor: 2,
            max_ticks: 64,
            max_attempts: 6,
        }
    }
}

/// 一次重连尝试应当做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    /// 本次尝试前等待多久。
    pub delay_ticks: u64,
    /// 调用方是否应改为停止重试。
    pub should_give_up: bool,
}

/// 消息的一个分段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// 助手或用户的散文文本。
    Text {
        /// 文本内容。
        text: String,
    },
    /// 模型请求的一次工具调用。
    ToolCall {
        /// 该调用。
        call: ToolCall,
    },
    /// 一次工具调用的结果。
    ToolResult {
        /// 该结果回应的是哪次调用。
        call_id: String,
        /// 结果文本。
        text: String,
    },
}

impl Part {
    /// 稳定的分段名称，用于追踪与测试。
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Text { .. } => "text",
            Self::ToolCall { .. } => "tool_call",
            Self::ToolResult { .. } => "tool_result",
        }
    }
}

/// 一条消息，由有序的分段列表构成。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    /// 谁在说话。
    pub role: AgentRole,
    /// 有序的分段。顺序是身份的一部分：两个分段相同但顺序不同的消息是不同的消息，
    /// 这使回放具备可比性。
    pub parts: Vec<Part>,
}

impl ChatMessage {
    /// 一条来自 `role` 的空消息。
    #[must_use]
    pub fn new(role: AgentRole) -> Self {
        Self {
            role,
            parts: Vec::new(),
        }
    }

    /// 追加一个分段。
    ///
    /// # Errors
    ///
    /// 超过 [`MAX_PARTS_PER_MESSAGE`] 时返回 [`ChatErrorCode::TooManyParts`]。
    pub fn push(&mut self, part: Part) -> Result<(), ChatError> {
        if self.parts.len() >= MAX_PARTS_PER_MESSAGE {
            return Err(ChatError::new(
                ChatErrorCode::TooManyParts,
                format!("already holding {MAX_PARTS_PER_MESSAGE} parts"),
            ));
        }
        self.parts.push(part);
        Ok(())
    }

    /// 有序的分段。
    #[must_use]
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// 分段数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// 消息是否没有任何分段。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

impl ReconnectPolicy {
    /// `attempt` 对应的延迟与放弃决定。
    ///
    /// 二者一起返回，这样调用方在询问延迟时无法不了解到是否应当停止。
    #[must_use]
    pub fn backoff(&self, attempt: u32) -> Backoff {
        Backoff {
            delay_ticks: self.delay_ticks(attempt),
            should_give_up: self.should_give_up(attempt),
        }
    }
}

/// 一份有序、可回放的消息日志。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageLog {
    messages: Vec<ChatMessage>,
}

impl MessageLog {
    /// 一份空日志。
    #[must_use]
    pub fn new() -> Self {
        Self {
            messages: Vec::new(),
        }
    }

    /// 追加一条消息。
    pub fn push(&mut self, message: ChatMessage) {
        self.messages.push(message);
    }

    /// 有序的消息。
    #[must_use]
    pub fn messages(&self) -> &[ChatMessage] {
        &self.messages
    }

    /// 消息数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// 日志是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// 按消息顺序、再按分段顺序返回每个分段。
    ///
    /// 这是 UI 重绘对话记录时执行的回放。由于输入顺序即存储顺序，结果具备可比性：
    /// 回放同一份日志两次会得到相等的向量，而仅在分段顺序上不同的两份日志则回放结果不同。
    #[must_use]
    pub fn replay(&self) -> Vec<Part> {
        let mut parts = Vec::new();
        for message in &self.messages {
            for part in &message.parts {
                parts.push(part.clone());
            }
        }
        parts
    }
}
