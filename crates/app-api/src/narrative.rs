//! 把模型生成的散文文本附加到世界真正接受的 proposal 上。
//!
//! # 模块结构
//!
//! 每个候选都会发生两件事，二者不可混为一谈：
//!
//! 1. **先提交 proposal。** 由 `world-sim` 裁决——accepted、stale、expired、malformed。
//!    本模块不持意见、也不提供旁路；它调用的是与其它所有作者通道相同的
//!    [`world_sim::WorldSession::submit_proposal`]。
//! 2. **附加散文文本，且当且仅当 proposal 被接受时。** 文本写入 `world-store` 的
//!    旁路通道，以被接受 proposal 的观察 tick 与该 tick 的下一个空闲序号为键。
//!
//! 顺序很重要。散文写在裁决*之后*，绝不提前，因此被拒绝的 proposal 永远不会留下一句
//! 描述未发生之事的文字。文本也从不进入 [`world_sim`] 的状态——它无法进入，因为本模块
//! 交给会话的唯一东西是 [`ProposalEnvelope`]，其载荷是一份冻结的意图记录。
//!
//! # 为什么 store 是可选的
//!
//! 若一轮中所有回复都没通过校验，就没有散文可写。此时调用方传入 `None`，本模块也从不打开
//! 旁路通道，从而保证无叙事路径（默认情形：`AiPump::narrative` 关闭）与叙事支持出现之前
//! 逐字节一致。当确实存在文本、却没有打开 store 时，这是调用方的 bug，会以
//! `NARRATIVE_STORE_UNAVAILABLE` 上报，而不是静默丢弃散文。
//!
//! # 读取路径
//!
//! 写出没人能读的散文只是半个功能，因此本模块掌管旁路通道的两半：上面的 [`submit_narrated`]
//! 写入，以及下面的批量读取（[`NarrativeBatch`]，由 [`crate::Workspace::narrative_query`]
//! 与宿主的 `narrative_query` 命令提供）。读取侧遵循三条规则：
//!
//! 1. **从不写入。** 读取不得创建旁路通道、追加行或推进 tick。从未叙事的世界上不存在
//!    `narrative.sqlite`，读取它返回「无行」，而不是在用户背后物化一个空数据库。
//! 2. **从不裁决何为真。** `intact` 在每次读取时都由存储的文本与存储的哈希
//!    （[`NarrativeRow::is_intact`]）重算，因此批量返回的是文件所述，而非写入者本意。
//! 3. **从不掩盖失败。** 旁路通道存在却打不开是一种错误，携带稳定的 `details.reason`，
//!    而不是一个假装成功的空列表。

use serde::{Deserialize, Serialize};
use world_domain::{ProposalEnvelope, Tick, WorldId};
use world_sim::WorldSession;
use world_store::{NarrativeRow, NarrativeStore, SqliteSaveSink};

use crate::ai::pump::Submission;
use crate::error::ApiError;

/// 一个 proposal，以及模型为它生成的散文（若有）。
#[derive(Debug, Clone)]
pub struct NarratedCandidate {
    envelope: ProposalEnvelope,
    text: Option<String>,
}

impl NarratedCandidate {
    /// 无散文的候选：确定性路径。
    #[must_use]
    pub fn plain(envelope: ProposalEnvelope) -> Self {
        Self {
            envelope,
            text: None,
        }
    }

    /// 附带模型句子的候选。
    #[must_use]
    pub fn narrated(envelope: ProposalEnvelope, text: impl Into<String>) -> Self {
        Self {
            envelope,
            text: Some(text.into()),
        }
    }

    /// 要提交的 proposal。
    #[must_use]
    pub fn envelope(&self) -> &ProposalEnvelope {
        &self.envelope
    }

    /// 散文（若有）。
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// 当该候选带有尚需存储的散文时为 `true`。
    #[must_use]
    pub fn has_text(&self) -> bool {
        self.text.is_some()
    }

    /// 把候选拆回其 envelope 与散文。
    ///
    /// 用于一轮需要放回、留待更晚 tick 的情形：pump 把 envelope 与句子保存在两个独立列表，
    /// 因此两半都必须取回，而非只取一个。
    #[must_use]
    pub fn into_parts(self) -> (ProposalEnvelope, Option<String>) {
        (self.envelope, self.text)
    }
}

/// 一轮中散文的处理结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NarrativeAttach {
    /// 写入旁路通道的行数。
    pub attached: u32,
    /// 被拒绝的散文数量，原因见 [`Self::last_code`]。
    pub refused: u32,
    /// 最近一次拒绝的稳定错误码（若有）。
    ///
    /// 取值为 `STALE_PROPOSAL`（世界拒绝了该 proposal，故句子无所描述）、
    /// `DUPLICATE_NARRATIVE`（该 proposal 已有散文，或槽位被占用）、
    /// `NARRATIVE_STORE_UNAVAILABLE`（有散文但未打开 store）之一。
    pub last_code: Option<&'static str>,
}

impl NarrativeAttach {
    /// 记录一次拒绝。
    fn refuse(&mut self, code: &'static str) {
        self.refused = self.refused.saturating_add(1);
        self.last_code = Some(code);
    }
}

/// 提交每个候选，并存储世界所接受者的散文。
///
/// 返回 [`Submission`] 增量（与 [`crate::ai::pump::submit_candidates`] 返回的计数器相同，
/// 因此 `AiPumpReport` 的含义保持不变），以及描述散文处理结果的 [`NarrativeAttach`]。
///
/// # 确定性
///
/// 此处没有任何东西对模拟可见：旁路写入发生在 `submit_proposal` 返回之后，并操作另一个文件，
/// 因此对同一 seed，`state_hash` 不因叙事模式是否开启而改变。
pub fn submit_narrated(
    session: &mut WorldSession<SqliteSaveSink>,
    mut store: Option<&mut NarrativeStore>,
    candidates: &[NarratedCandidate],
) -> (Submission, NarrativeAttach) {
    let applied_before = session.proposals_applied();
    let rejected_before = session.proposals_rejected();
    let expired_before = session.proposals_expired();

    let mut attach = NarrativeAttach::default();
    for candidate in candidates {
        let outcome = session.submit_proposal(candidate.envelope.clone());
        let Some(text) = candidate.text() else {
            continue;
        };
        // 先取世界的裁决，之后才处理散文。被拒绝的 proposal 无可供句子描述的内容，
        // 因此以世界自身的错误码拒绝。
        let accepted = match &outcome {
            Ok(decision) if decision.is_accepted() => true,
            Ok(decision) => {
                attach.refuse(decision.code());
                false
            }
            Err(_) => {
                attach.refuse("PROPOSAL_NOT_SUBMITTED");
                false
            }
        };
        if !accepted {
            continue;
        }
        let Some(target) = store.as_deref_mut() else {
            attach.refuse("NARRATIVE_STORE_UNAVAILABLE");
            continue;
        };
        let tick = candidate.envelope.base_tick();
        let world_id = candidate.envelope.world_id();
        let sequence = match target.next_sequence(world_id, tick) {
            Ok(sequence) => sequence,
            Err(_) => {
                attach.refuse("NARRATIVE_STORE_UNAVAILABLE");
                continue;
            }
        };
        let row = NarrativeRow::new(
            world_id,
            tick,
            sequence,
            candidate.envelope.proposal_id().as_str(),
            candidate.envelope.subject_id().to_string(),
            candidate.envelope.kind().as_str(),
            text,
        );
        match target.append(&row) {
            Ok(()) => attach.attached = attach.attached.saturating_add(1),
            Err(error) => attach.refuse(error.code()),
        }
    }

    let submission = Submission {
        submitted: narrow(
            session.proposals_applied() - applied_before + session.proposals_rejected()
                - rejected_before
                + session.proposals_expired()
                - expired_before,
        ),
        accepted: narrow(session.proposals_applied() - applied_before),
        rejected: narrow(session.proposals_rejected() - rejected_before),
        expired: narrow(session.proposals_expired() - expired_before),
    };
    (submission, attach)
}

/// 将计数器增量饱和到 `u32`，与 `AiPumpReport` 的字段一致。
fn narrow(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

// --------------------------------------------------------------------------------- 读取路径

/// 请求未指定时，叙事读取所用的默认 `limit`。
pub const DEFAULT_NARRATIVE_LIMIT: u32 = 200;

/// API 所提供的最大 `limit`。
///
/// 更大的请求会被夹取，而非拒绝：读取者要超过上限的行数，与要恰好等于上限的行数所求相同，
/// 报错只会凭空制造失败。
pub const MAX_NARRATIVE_LIMIT: u32 = 1000;

/// 当 `world_id` 指向磁盘上不存在的世界时的 `details.reason`。
///
/// 与 `export` 使用同一字符串，因此一个 UI 分支即可覆盖所有「那个世界不在」的情形。
pub const REASON_WORLD_NOT_FOUND: &str = crate::export::cards::REASON_WORLD_NOT_FOUND;

/// 当旁路通道本应可读却不可读时的 `details.reason`。
///
/// 与写入侧 [`NarrativeAttach::last_code`] 已上报的错误码逐字相同（JOB-0009），
/// 因此同一失败在通道的两半保持同一名称。
pub const REASON_STORE_UNAVAILABLE: &str = "NARRATIVE_STORE_UNAVAILABLE";

/// 一次叙事读取请求（叙事契约 §3.2）。
///
/// 所有字段皆可选，因为三个「全部」的答案才是有用的：当前打开的世界、其整段历史、默认分页大小。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NarrativeRequest {
    /// 要读取的世界，32 位十六进制。`None` 读取工作区当前打开的世界。
    pub world_id: Option<String>,
    /// 要读取的单个 tick。`None` 读取整个世界。
    pub tick: Option<u64>,
    /// 请求的行数；省略时取 [`DEFAULT_NARRATIVE_LIMIT`]，上限为 [`MAX_NARRATIVE_LIMIT`]。
    pub limit: Option<u32>,
}

/// 一段跨越 IPC 边界的散文（§3.2）。
///
/// 刻意不复用 [`NarrativeRow`]：那个类型是 store 的记录，携带读取者并不需要的字段
/// （每行的 `subject`、`kind`、`world_id`），在此保留一个 DTO 意味着当 store 的 schema
/// 增长时，线路上的形态不会漂移。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NarrativeRowDto {
    /// 观察该情境时的 tick。
    pub tick: u64,
    /// 在该 tick 内的位置，从零开始计数。
    pub sequence: u64,
    /// 该句子所描述的被接受 proposal。
    pub proposal_id: String,
    /// 散文原文，逐字保留。
    pub text: String,
    /// `blake3(text)`，64 位小写十六进制。
    pub text_hash: String,
    /// 存储的哈希是否仍与存储的文本一致（§3.2）。
    pub intact: bool,
}

/// 旁路通道的一页（§3.2）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NarrativeBatch {
    /// 被读取的世界，32 位十六进制。
    pub world_id: String,
    /// 所请求的 tick，或 `None` 表示整世界读取。
    pub tick: Option<u64>,
    /// 散文本身，至多 `limit` 行。
    pub rows: Vec<NarrativeRowDto>,
    /// 该世界（或该 tick）所持有的行数，与 `limit` 无关。
    pub total: u64,
    /// 当 `rows` 是被截断的视图（即 `total > rows.len()`）时为 `true`。
    pub truncated: bool,
}

impl From<NarrativeRow> for NarrativeRowDto {
    fn from(row: NarrativeRow) -> Self {
        // 在任何字段被移动之前读取：该检查同时借用 `text` 与 `text_hash`。
        let intact = row.is_intact();
        Self {
            tick: row.tick.get(),
            sequence: row.sequence,
            proposal_id: row.proposal_id,
            text: row.text,
            text_hash: hex32(&row.text_hash),
            intact,
        }
    }
}

/// 请求实际得到的行上限：省略时取默认，为 `0` 或超过上限时取上限。
#[must_use]
pub fn narrative_limit(requested: Option<u32>) -> u32 {
    match requested {
        None => DEFAULT_NARRATIVE_LIMIT,
        Some(0) => MAX_NARRATIVE_LIMIT,
        Some(limit) => limit.min(MAX_NARRATIVE_LIMIT),
    }
}

/// 对旁路通道从未创建的世界的答复：无行，且不写入任何东西。
#[must_use]
pub fn empty_narrative_batch(world_id: WorldId, tick: Option<Tick>) -> NarrativeBatch {
    NarrativeBatch {
        world_id: world_id.to_hex(),
        tick: tick.map(Tick::get),
        rows: Vec::new(),
        total: 0,
        truncated: false,
    }
}

/// 读取世界旁路通道的一页（§3.2）。
///
/// `store` 是该世界的旁路通道，或在调用方无法打开时为 `None`。`None` 是一种错误而非空页：
/// 「散文不可达」与「没有散文」是不同的答案，面板只能针对前者给出正确的补救。
///
/// `total` 是真实计数——整世界读取时为 [`NarrativeStore::count`]，按 tick 限定读取时为
/// 该 tick 的完整行数——因此它不随 `limit` 变化。
///
/// # Errors
///
/// 当 `store` 为 `None` 时返回带 [`crate::ErrorCode::Internal`] 的 [`ApiError`]；
/// 读取失败时返回带 [`crate::ErrorCode::Internal`] 与 store 自身消息的 [`ApiError`]。
pub fn narrative_batch(
    world_id: WorldId,
    tick: Option<Tick>,
    limit: Option<u32>,
    store: Option<&NarrativeStore>,
    correlation_id: &str,
) -> Result<NarrativeBatch, ApiError> {
    // 计数接缝：统计的是尝试而非成功，因为「面板没显示任何散文」正是诊断包最常被问及的情形。
    let outcome = narrative_batch_inner(world_id, tick, limit, store, correlation_id);
    crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::NarrativeQuery);
    if let Err(error) = &outcome {
        crate::diagnostics::record_error(error, "narrative_query");
    }
    outcome
}

/// [`narrative_batch`] 的主体，不含计数接缝。
fn narrative_batch_inner(
    world_id: WorldId,
    tick: Option<Tick>,
    limit: Option<u32>,
    store: Option<&NarrativeStore>,
    correlation_id: &str,
) -> Result<NarrativeBatch, ApiError> {
    let limit = narrative_limit(limit);
    let Some(store) = store else {
        return Err(store_unavailable(
            format!(
                "the narrative side channel of world {} is not open",
                world_id.to_hex()
            ),
            correlation_id,
        ));
    };

    let (mut rows, total) = match tick {
        Some(tick) => {
            let rows = store
                .rows_for_tick(world_id, tick)
                .map_err(|error| read_failure(world_id, Some(tick), &error, correlation_id))?;
            let total = u64::try_from(rows.len()).unwrap_or(u64::MAX);
            (rows, total)
        }
        None => {
            let total = store
                .count(world_id)
                .map_err(|error| read_failure(world_id, None, &error, correlation_id))?;
            let rows = store
                .rows_for_world(world_id)
                .map_err(|error| read_failure(world_id, None, &error, correlation_id))?;
            (rows, total)
        }
    };

    rows.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    // 与实际返回的内容比较，因此它在截断之后才计算：以 `limit = 2` 供出三条存储行，
    // 正是该标志所指的情形。
    let truncated = total > u64::try_from(rows.len()).unwrap_or(u64::MAX);

    Ok(NarrativeBatch {
        world_id: world_id.to_hex(),
        tick: tick.map(Tick::get),
        rows: rows.into_iter().map(NarrativeRowDto::from).collect(),
        total,
        truncated,
    })
}

/// 当 `world_id` 指向磁盘上不存在的世界时的 §3.3 错误。
#[must_use]
pub fn world_not_found(message: impl Into<String>, correlation_id: &str) -> ApiError {
    ApiError::invalid_argument(message, correlation_id)
        .with_details(serde_json::json!({ "reason": REASON_WORLD_NOT_FOUND }))
}

/// 当旁路通道无法作为 store 打开或读取时的 §3.3 错误。
#[must_use]
pub fn store_unavailable(message: impl Into<String>, correlation_id: &str) -> ApiError {
    ApiError::internal(message, correlation_id)
        .with_details(serde_json::json!({ "reason": REASON_STORE_UNAVAILABLE }))
}

/// 包装一次 store 读取失败，把底层错误保留在消息中（§3.3）。
fn read_failure(
    world_id: WorldId,
    tick: Option<Tick>,
    source: &impl std::fmt::Display,
    correlation_id: &str,
) -> ApiError {
    let scope = match tick {
        Some(tick) => format!("at tick {}", tick.get()),
        None => "for the whole world".to_string(),
    };
    ApiError::internal(
        format!(
            "cannot read the narrative side channel of world {} {scope}: {source}",
            world_id.to_hex()
        ),
        correlation_id,
    )
}

/// 把 `bytes` 表示为 64 位小写十六进制，与 `blake3` 打印的文本形式相同。
fn hex32(bytes: &[u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(64);
    for byte in bytes {
        // 向 `String` 写入不会失败。
        let _ = write!(text, "{byte:02x}");
    }
    text
}
