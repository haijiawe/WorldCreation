//! proposal 接入：外部 proposal 变成 being 的 intent，或者不变成。
//!
//! 系统的模型侧从不写状态。它提交一个
//! [`world_domain::ProposalEnvelope`]，描述某个 being *应该尝试做什么*；本模块
//! 判断该 proposal 是否仍然描述它生成时所依据的世界，并且只在
//! 答案为是时，把它转成单次 [`Mutation::SetBeingIntent`] 写入外加一条
//! `proposal.accepted` 事实。
//!
//! # intent 是输入，不是输出
//!
//! 这道缝隙让“模型选择、世界决定发生什么”成为可检查的命题，
//! 而不只是愿景：
//!
//! * 这次写入由 [`SYSTEM_PROPOSAL_INTAKE`] 撰写，该通道 *不是* 已注册的
//!   模拟系统，并且落在 [`world_domain::Stage::ValidateInputs`]——这个阶段
//!   专为输入而存在，位于该 tick 的任何系统运行之前；
//! * [`crate::applier::apply`] 拒绝来自其他任何系统的该 mutation，因此模拟
//!   系统即使意外也无法凭空发明 intent；
//! * [`crate::systems::needs_system`] 与 [`crate::systems::movement_system`] 读取 intent
//!   而从不写入它。
//!
//! # 裁决顺序
//!
//! 各项检查按固定顺序执行，第一个失败即胜出，因此同一份 envelope 总是
//! 产生同一结果：
//!
//! 1. proposal 指向另一个世界 → [`PERMISSION_DENIED`]，不记录任何事实；
//! 2. `expires_at_tick < current tick` → `proposal.expired`，按过期计数；
//! 3. [`subject_fingerprint`] 与 envelope 的 `context_hash` 不同（包括“该
//!    主体已不存在”）→ `proposal.stale`，附 [`STALE_PROPOSAL`]；
//! 4. `kind` 不是 [`world_domain::PROPOSAL_KIND_BEING_ACTION`] → `proposal.unknown_kind`；
//! 5. payload 不是合法的 [`BeingActionPayload`]（或指明了与 envelope 不同的
//!    being）→ `proposal.malformed`；
//! 6. 否则写入 intent 并追加 `proposal.accepted`。
//!
//! 过期刻意先于陈旧检查：一份超时的 proposal 就是过期的，
//! 无论其主体发生了什么，操作者查看的计数器应当显示
//! “太迟”而不是“陈旧”。
//!
//! # 主体指纹
//!
//! [`subject_fingerprint`] 是 `blake3(postcard(subject's physical record))`。它恰好覆盖
//! proposal 可行性所依赖的事实——身份、地点、饥饿度、能量、存活——
//! 并刻意既不覆盖 being 的 `name`（改名不得使 proposal 失效），
//! 也不覆盖其 intent（intent 正是 proposal *产出* 的东西；把它纳入会让
//! 每个被接受的 proposal 都使同一 being 的下一个 proposal 失效）。指纹中没有任何
//! 东西读取时钟，因此同一主体状态总是散列出相同的值。
//!
//! # Replay
//!
//! 被接受的 proposal 是 tick 的输入，因此必须作为输入重放。会话
//! 记录本模块返回的变更集，并在 `Stage::ValidateInputs` 中于该 tick 的系统运行
//! 之前重新应用它，这就是为什么 [`crate::session::WorldSession::replay_to`]
//! 能复现一个由已接受 proposal 引导的世界。

use core::fmt;

use serde::Serialize;
use world_domain::{
    BeingActionPayload, CausedBy, EntityId, EventActor, KindId, PROPOSAL_KIND_BEING_ACTION,
    Payload, ProposalEnvelope, ProposalId, Stage, SystemId, Tick,
};

use crate::applier::{self, ApplyContext};
use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::ApplyError;
use crate::state::WorldState;

/// proposal 接入通道的标识符。
///
/// 这 **不是** 已注册系统：它从不出现于 `SystemRegistry`，也不拥有任何
/// stage、节奏或 lens。它的存在是为了让 `SetBeingIntent` mutation 有一个区别于
/// 每个真实系统的作者，并且使其 RNG 流（若它曾抽取过）不会
/// 与真实系统的相撞。
///
/// 已注册系统的编号为 `1..=999`。非注册系统的作者使用
/// `>= 1000`，从而让两个编号空间不再重叠——先前的 id `7`
/// 曾静默地与 `agriculture_system` 相撞。
///
/// 它刻意 *不是* 已注册的 [`crate::system::System`]：它不运行任何模拟
/// 逻辑，只携带写入 [`crate::change::Mutation::SetBeingIntent`] 的权限。
/// 值 `7` 是六个 batch-1 系统之后的下一空槽位
/// (`1` calendar … `6` narrative)，并由 JOB-0005 契约冻结。
pub const SYSTEM_PROPOSAL_INTAKE: SystemId = SystemId::new(1000);

/// 当 proposal 被接受且其 intent 落地时记录的事件类型。
pub const EVENT_PROPOSAL_ACCEPTED: &str = "proposal.accepted";

/// 当 proposal 在 `expires_at_tick` 之后到达时记录的事件类型。
pub const EVENT_PROPOSAL_EXPIRED: &str = "proposal.expired";

/// 当主体不再匹配 proposal 的 `context_hash` 时记录的事件类型。
pub const EVENT_PROPOSAL_STALE: &str = "proposal.stale";

/// 当 proposal 的 `kind` 不是已知 proposal 类型时记录的事件类型。
pub const EVENT_PROPOSAL_UNKNOWN_KIND: &str = "proposal.unknown_kind";

/// 当 proposal 的 payload 无法解码时记录的事件类型。
pub const EVENT_PROPOSAL_MALFORMED: &str = "proposal.malformed";

/// 拒绝码：自 proposal 生成以来世界已经前进。
///
/// 也用于过期，因为“太迟”是“不再为真”的一种形式。
pub const STALE_PROPOSAL: &str = "STALE_PROPOSAL";

/// 拒绝码：proposal 本身格式不正确（未知 kind、坏 payload）。
pub const INVALID_ARGUMENT: &str = "INVALID_ARGUMENT";

/// 拒绝码：proposal 在此没有权限（它指向另一个世界）。
pub const PERMISSION_DENIED: &str = "PERMISSION_DENIED";

/// 被接受的 proposal 所报告的结果码。
pub const ACCEPTED: &str = "ACCEPTED";

/// 一个被接受且其 intent 已写入的 proposal。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcceptedProposal {
    /// proposal 的幂等键；在每个世界中唯一。
    pub proposal_id: ProposalId,
    /// proposal 生成时所依据的 tick。
    pub base_tick: Tick,
    /// intent 被写入其输入阶段的 tick。
    ///
    /// 这是 intent 生效的 tick：该 tick 的系统会读取它。
    pub accepted_at_tick: Tick,
    /// proposal 被接受时所依据的主体指纹。
    ///
    /// 将其存储而非重新计算，是为了让被接受的 proposal 可以对照它落地时的
    /// 快照审计，即使主体后来已经变化。
    pub context_hash: [u8; 32],
}

/// 一份已提交 proposal 的处置结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProposalOutcome {
    /// intent 已写入；世界将在本 tick 对它行动。
    Accepted(AcceptedProposal),
    /// proposal 被拒绝，世界没有任何改变。
    Rejected {
        /// 稳定的机器可读码：[`STALE_PROPOSAL`]、[`INVALID_ARGUMENT`] 或
        /// [`PERMISSION_DENIED`].
        code: &'static str,
        /// 供日志使用的人类可读说明。绝不散列进状态。
        detail: String,
    },
}

impl ProposalOutcome {
    /// 当 proposal 被接受时返回 `true`。
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted(_))
    }

    /// 稳定结果码：[`ACCEPTED`] 或拒绝码。
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Accepted(_) => ACCEPTED,
            Self::Rejected { code, .. } => code,
        }
    }
}

impl fmt::Display for ProposalOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Accepted(accepted) => write!(
                formatter,
                "accepted {} at tick {}",
                accepted.proposal_id, accepted.accepted_at_tick
            ),
            Self::Rejected { code, detail } => write!(formatter, "rejected {code}: {detail}"),
        }
    }
}

/// proposal 主体的物理记录，其散列方式见
/// [`subject_fingerprint`].
///
/// 字段顺序就是哈希输入：只能追加，绝不为不同含义复用同一
/// 字段，否则每个已存储的 `context_hash` 都会静默改变含义。
#[derive(Serialize)]
struct SubjectRecord {
    /// 主体 being。
    being: EntityId,
    /// 主体所在的位置。
    location: EntityId,
    /// 饥饿度，单位为基点。
    hunger: i32,
    /// 能量，单位为基点。
    energy: i32,
    /// 主体是否存活。
    alive: bool,
}

/// `subject` 当前状态的因果指纹；若不存在这样的 being 则为 `None`。
///
/// 生成 proposal 的调用方把该值存入 envelope 的 `context_hash`；
/// 接入通道在落地时重新计算，并在两者不同时拒绝该 proposal，
/// 这正是“模型基于一个已不存在的世界作出的决定”变成拒绝而非
/// 意外的方式。
///
/// 该哈希只覆盖主体的物理记录——关于包含什么、更重要的是不包含什么，
/// 见模块文档。
#[must_use]
pub fn subject_fingerprint(state: &WorldState, subject: EntityId) -> Option<[u8; 32]> {
    let being = state.society.beings.get(&subject)?;
    let record = SubjectRecord {
        being: being.id,
        location: being.location,
        hunger: being.hunger.get(),
        energy: being.energy.get(),
        alive: being.alive,
    };
    let bytes = postcard::to_allocvec(&record).ok()?;
    Some(*blake3::hash(&bytes).as_bytes())
}

/// proposal 在转成结果与事件之前被拒绝的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    /// 晚于 `expires_at_tick`。
    Expired,
    /// 主体已消失或其物理记录已改变。
    Stale,
    /// `kind` 不是已知的 proposal 类型。
    UnknownKind,
    /// payload 无法解码为 `being_action` payload。
    Malformed,
    /// envelope 指向另一个世界。
    ForeignWorld,
}

impl Cause {
    /// 向调用方报告的拒绝码。
    const fn code(self) -> &'static str {
        match self {
            Self::Expired | Self::Stale => STALE_PROPOSAL,
            Self::UnknownKind | Self::Malformed => INVALID_ARGUMENT,
            Self::ForeignWorld => PERMISSION_DENIED,
        }
    }

    /// 记录该拒绝的事件类型（若确实记录）。
    ///
    /// 指向另一个世界的 proposal 不在此记录：它从来不是本世界的
    /// 输入，把它写进本世界叙事会让一份错投的 proposal
    /// 改写不属于它的历史。
    const fn event_kind(self) -> Option<&'static str> {
        match self {
            Self::Expired => Some(EVENT_PROPOSAL_EXPIRED),
            Self::Stale => Some(EVENT_PROPOSAL_STALE),
            Self::UnknownKind => Some(EVENT_PROPOSAL_UNKNOWN_KIND),
            Self::Malformed => Some(EVENT_PROPOSAL_MALFORMED),
            Self::ForeignWorld => None,
        }
    }
}

/// 一份已裁决的 proposal：要报告的结果、记录该裁决的变更集，以及
/// 该裁决是否为过期。
///
/// 会话需要把三者分开：结果回给提交者，变更集是它必须重放的
/// 输入，而“过期”与“拒绝”分开计数，因为超时的 proposal
/// 并不是错误的 proposal。
pub(crate) struct Landed {
    /// 向调用方告知的内容。
    pub(crate) outcome: ProposalOutcome,
    /// 使裁决成为事实的写入。对外世界 proposal 为空。
    pub(crate) changes: ChangeSet,
    /// proposal 是否因来迟而被拒绝。
    pub(crate) expired: bool,
}

/// 在不写任何东西的情况下对 `state` 裁决 `envelope`。
///
/// 这是会话在 proposal 到达时调用的那一半：它对照当前世界进行校验，
/// 并产生将在下一个 tick 边界落地的变更集。把裁决与落地分开，
/// 正是让一次提交不会在 tick 之外写入的原因。
///
/// # Errors
///
/// 仅当裁决自身的事件草稿无法构建时（事件类型不是合法的 [`KindId`]）
/// 才返回 [`ApplyError`]。一个 *拒绝* proposal 的裁决不是错误：
/// 它是 [`ProposalOutcome::Rejected`]，因为拒绝一份坏 proposal 是正常
/// operation.
pub(crate) fn evaluate(
    state: &WorldState,
    envelope: &ProposalEnvelope,
) -> Result<Landed, ApplyError> {
    decide(state, envelope)
}

/// 对 `state` 裁决 `envelope`，并在一步内落地该裁决。
///
/// 这是没有自己 tick 边界的调用方所用的——测试，或拥有 tick 的
/// 宿主。会话不用它：会话在 proposal 到达时用 [`evaluate`] 裁决，并在 tick
/// 边界用 [`land_decision`] 落地，从而任何提交都不会在 tick 之外写入。
///
/// # Errors
///
/// 当裁决的写入无法落地时返回 [`ApplyError`]——例如叙事
/// 已无剩余序号时。被拒绝的 proposal 不是错误。
#[cfg(test)]
pub(crate) fn land(
    state: &mut WorldState,
    envelope: &ProposalEnvelope,
) -> Result<Landed, ApplyError> {
    let landed = decide(state, envelope)?;
    land_decision(state, landed.changes.clone())?;
    Ok(landed)
}

/// 在当前 tick 的输入阶段应用一个已裁决的变更集。
///
/// 将其拆出，是为了让会话能持有裁决的写入并稍后落地而无需重新裁决：
/// 裁决是对照一个在这两点之间不会改变的世界作出的（tick 只会
/// 在同一会话内向前推进，而加载会清除持有的裁决）。
///
/// # Errors
///
/// 当某次写入非法时，由 [`crate::applier::apply`] 返回 [`ApplyError`]。
/// moved.
pub(crate) fn land_decision(state: &mut WorldState, changes: ChangeSet) -> Result<(), ApplyError> {
    if changes.is_empty() {
        return Ok(());
    }
    let context = ApplyContext::new(
        state.meta.tick,
        SYSTEM_PROPOSAL_INTAKE,
        Stage::ValidateInputs,
    );
    applier::apply(state, &changes, &context)?;
    Ok(())
}

/// 在不写任何东西的情况下裁决一份 proposal。
fn decide(state: &WorldState, envelope: &ProposalEnvelope) -> Result<Landed, ApplyError> {
    let current = state.meta.tick;

    if envelope.world_id() != state.meta.world_id {
        return refuse(
            state,
            envelope,
            Cause::ForeignWorld,
            format!(
                "proposal targets world {} but this session owns {}",
                envelope.world_id(),
                state.meta.world_id
            ),
        );
    }

    if envelope.expires_at_tick() < current {
        return refuse(
            state,
            envelope,
            Cause::Expired,
            format!(
                "proposal expired at tick {} and arrived at tick {current}",
                envelope.expires_at_tick()
            ),
        );
    }

    let fingerprint = subject_fingerprint(state, envelope.subject_id());
    if fingerprint.as_ref() != Some(envelope.context_hash().as_bytes()) {
        let detail = match fingerprint {
            Some(found) => format!(
                "subject {} changed since the proposal was generated (context hash {} != {})",
                envelope.subject_id(),
                hex(&found),
                hex(envelope.context_hash().as_bytes())
            ),
            None => format!(
                "subject {} does not exist in this world",
                envelope.subject_id()
            ),
        };
        return refuse(state, envelope, Cause::Stale, detail);
    }

    if envelope.kind().as_str() != PROPOSAL_KIND_BEING_ACTION {
        return refuse(
            state,
            envelope,
            Cause::UnknownKind,
            format!(
                "unknown proposal kind '{}', only '{PROPOSAL_KIND_BEING_ACTION}' is understood",
                envelope.kind()
            ),
        );
    }

    let Ok(payload) = BeingActionPayload::from_bytes(envelope.payload().as_bytes()) else {
        return refuse(
            state,
            envelope,
            Cause::Malformed,
            format!(
                "payload of {} bytes is not a valid being-action payload",
                envelope.payload().len()
            ),
        );
    };
    if payload.being_id() != envelope.subject_id() {
        return refuse(
            state,
            envelope,
            Cause::Malformed,
            format!(
                "payload names being {} but the envelope names {}",
                payload.being_id(),
                envelope.subject_id()
            ),
        );
    }

    // 接受：intent 写入与记录它的事实同处一个变更集，因此
    // 要么两者都落地，要么都不落地。
    let intent = payload.intent();
    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetBeingIntent {
        id: envelope.subject_id(),
        intent,
    });
    changes.push(Mutation::AppendEvent {
        draft: event_draft(
            EVENT_PROPOSAL_ACCEPTED,
            envelope.subject_id(),
            envelope.proposal_id(),
            Payload::new(payload.to_bytes()),
        )?,
    });

    Ok(Landed {
        outcome: ProposalOutcome::Accepted(AcceptedProposal {
            proposal_id: envelope.proposal_id().clone(),
            base_tick: envelope.base_tick(),
            accepted_at_tick: current,
            context_hash: *envelope.context_hash().as_bytes(),
        }),
        changes,
        expired: false,
    })
}

/// 构建拒绝结果，并在主体仍可寻址时构建其事件。
///
/// 只有当其主体存在时，拒绝才会被写入叙事：关于一个状态从未听说过的
/// 主体的事件是悬空事实，[`crate::applier::apply`] 会
/// 拒绝这些。计数器与返回的结果仍然记录该拒绝。
fn refuse(
    state: &WorldState,
    envelope: &ProposalEnvelope,
    cause: Cause,
    detail: String,
) -> Result<Landed, ApplyError> {
    let mut changes = ChangeSet::new();
    if let Some(kind) = cause.event_kind()
        && state.has_entity(envelope.subject_id())
    {
        changes.push(Mutation::AppendEvent {
            draft: event_draft(
                kind,
                envelope.subject_id(),
                envelope.proposal_id(),
                Payload::new(Vec::new()),
            )?,
        });
    }
    Ok(Landed {
        outcome: ProposalOutcome::Rejected {
            code: cause.code(),
            detail,
        },
        changes,
        expired: cause == Cause::Expired,
    })
}

/// 构建一个由接入通道代表某份 proposal 撰写的事件草稿。
///
/// 因果链接是 proposal id，这正是让操作者可以问“这份
/// proposal 做了什么”并同时得到被接受与被拒绝尝试的原因。
fn event_draft(
    kind: &'static str,
    subject: EntityId,
    proposal_id: &ProposalId,
    payload: Payload,
) -> Result<EventDraft, ApplyError> {
    let kind = KindId::new(kind).map_err(|source| ApplyError::InvalidEvent {
        detail: source.to_string(),
    })?;
    Ok(
        EventDraft::new(kind, EventActor::System(SYSTEM_PROPOSAL_INTAKE), subject)
            .with_payload(payload)
            .with_caused_by(CausedBy::Proposal(proposal_id.clone())),
    )
}

/// 把 32 字节哈希渲染为小写十六进制，仅用于拒绝详情。
fn hex(bytes: &[u8; 32]) -> String {
    use core::fmt::Write as _;

    let mut text = String::with_capacity(64);
    for byte in bytes {
        // 写入 `String` 不可能失败；结果被刻意丢弃。
        let _ = write!(text, "{byte:02x}");
    }
    text
}

#[cfg(test)]
mod tests {
    use world_domain::{
        BasisPoints, BeingIntent, ContextHash, EntityKind, Grams, KindId, Payload, ProposalId,
        Source, WorldId,
    };

    use super::*;
    use crate::state::{Being, Location, Region, Society};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn region_id() -> EntityId {
        id(EntityKind::Region, 1)
    }

    fn location_id() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn being_id() -> EntityId {
        id(EntityKind::Being, 1)
    }

    fn world_id() -> WorldId {
        WorldId::from_bytes([0x33; 16])
    }

    fn state() -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_id = world_id();
        state.meta.name = "proposal-test".to_owned();
        state.physical.regions.insert(
            region_id(),
            Region {
                id: region_id(),
                name: "R".to_owned(),
                climate_code: 5,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            },
        );
        state.physical.locations.insert(
            location_id(),
            Location {
                id: location_id(),
                region: region_id(),
                name: "L".to_owned(),
                food_stock: Grams::new(10),
                food_capacity: Grams::new(100),
                regen_per_tick: Grams::ZERO,
            },
        );
        state.society.beings.insert(
            being_id(),
            Being {
                id: being_id(),
                name: "B".to_owned(),
                location: location_id(),
                hunger: BasisPoints::new(1_000),
                energy: BasisPoints::new(5_000),
                alive: true,
            },
        );
        state
    }

    fn envelope(state: &WorldState, intent: BeingIntent) -> ProposalEnvelope {
        envelope_with(
            state,
            intent,
            state.meta.tick,
            KindId::new(PROPOSAL_KIND_BEING_ACTION).unwrap(),
        )
    }

    fn envelope_with(
        state: &WorldState,
        intent: BeingIntent,
        expires_at_tick: Tick,
        kind: KindId,
    ) -> ProposalEnvelope {
        let payload = BeingActionPayload::new(being_id(), intent).to_bytes();
        ProposalEnvelope::new(
            ProposalId::new("prop-1").expect("proposal id"),
            state.meta.world_id,
            state.meta.tick,
            expires_at_tick,
            ContextHash::from_bytes(subject_fingerprint(state, being_id()).expect("fingerprint")),
            Source::Model,
            being_id(),
            kind,
            Payload::new(payload),
        )
        .expect("proposal envelope")
    }

    #[test]
    fn the_fingerprint_ignores_the_name_and_the_intent() {
        let baseline = state();
        let hash = subject_fingerprint(&baseline, being_id()).expect("fingerprint");

        // 改名不得使 proposal 失效。
        let mut renamed = baseline.clone();
        renamed
            .society
            .beings
            .get_mut(&being_id())
            .expect("being")
            .name = "renamed".to_owned();
        assert_eq!(subject_fingerprint(&renamed, being_id()), Some(hash));

        // intent 是 proposal 的产物，因此写入它不得使下一个失效。
        let mut with_intent = baseline.clone();
        with_intent
            .society
            .intents
            .insert(being_id(), BeingIntent::Forage);
        assert_eq!(subject_fingerprint(&with_intent, being_id()), Some(hash));

        // tick 也不属于该记录：同一主体永远散列出相同的值。
        let mut next_tick = baseline.clone();
        next_tick.meta.tick = Tick::new(9);
        assert_eq!(subject_fingerprint(&next_tick, being_id()), Some(hash));
    }

    #[test]
    fn the_fingerprint_tracks_the_physical_record() {
        let baseline = state();
        let hash = subject_fingerprint(&baseline, being_id()).expect("fingerprint");
        for mutate in [
            (|s: &mut WorldState| {
                s.society.beings.get_mut(&being_id()).expect("being").hunger =
                    BasisPoints::new(1_001);
            }) as fn(&mut WorldState),
            |s: &mut WorldState| {
                s.society.beings.get_mut(&being_id()).expect("being").energy =
                    BasisPoints::new(4_999);
            },
            |s: &mut WorldState| {
                s.society.beings.get_mut(&being_id()).expect("being").alive = false;
            },
        ] {
            let mut changed = baseline.clone();
            mutate(&mut changed);
            assert_ne!(
                subject_fingerprint(&changed, being_id()),
                Some(hash),
                "a physical change must change the fingerprint"
            );
        }
        assert_eq!(
            subject_fingerprint(&baseline, id(EntityKind::Being, 99)),
            None
        );
    }

    #[test]
    fn an_accepted_proposal_writes_the_intent_and_records_the_fact() {
        let mut state = state();
        let envelope = envelope(&state, BeingIntent::Rest);
        let Landed {
            outcome, changes, ..
        } = land(&mut state, &envelope).expect("landed");

        assert!(outcome.is_accepted());
        assert_eq!(state.society.intent_of(being_id()), BeingIntent::Rest);
        assert_eq!(changes.len(), 2, "one intent write plus one accepted event");

        let accepted = match &outcome {
            ProposalOutcome::Accepted(accepted) => accepted,
            ProposalOutcome::Rejected { code, .. } => panic!("rejected with {code}"),
        };
        assert_eq!(accepted.accepted_at_tick, state.meta.tick);
        assert_eq!(accepted.base_tick, state.meta.tick);
        assert_eq!(state.narrative.events.len(), 1);
        let event = &state.narrative.events[0];
        assert_eq!(event.kind().as_str(), EVENT_PROPOSAL_ACCEPTED);
        assert_eq!(event.payload().as_bytes(), envelope.payload().as_bytes());
        assert_eq!(
            event.caused_by(),
            Some(&CausedBy::Proposal(ProposalId::new("prop-1").unwrap()))
        );
    }

    #[test]
    fn a_late_proposal_expires_before_anything_else_is_checked() {
        // 在第 0 tick 生成，而世界随后越过了该 proposal 的过期时间。
        let mut state = state();
        let envelope = envelope_with(
            &state,
            BeingIntent::Forage,
            Tick::new(10),
            KindId::new(PROPOSAL_KIND_BEING_ACTION).unwrap(),
        );
        state.meta.tick = Tick::new(11);

        let Landed {
            outcome, changes, ..
        } = land(&mut state, &envelope).expect("landed");
        assert_eq!(outcome.code(), STALE_PROPOSAL);
        match outcome {
            ProposalOutcome::Rejected { detail, .. } => {
                assert!(detail.contains("expired"), "detail was {detail}");
            }
            ProposalOutcome::Accepted(_) => panic!("a late proposal must not be accepted"),
        }
        assert_eq!(
            state.narrative.events[0].kind().as_str(),
            EVENT_PROPOSAL_EXPIRED
        );
        assert_eq!(changes.len(), 1, "only the expired fact, no intent write");
        assert_eq!(state.society.intent_of(being_id()), BeingIntent::Idle);
    }

    #[test]
    fn a_changed_subject_makes_the_proposal_stale_even_if_the_expiry_allows_it() {
        let mut state = state();
        let envelope = envelope(&state, BeingIntent::Forage);
        state
            .society
            .beings
            .get_mut(&being_id())
            .expect("being")
            .hunger = BasisPoints::new(2_000);

        let Landed { outcome, .. } = land(&mut state, &envelope).expect("landed");
        assert_eq!(outcome.code(), STALE_PROPOSAL);
        assert_eq!(state.society.intent_of(being_id()), BeingIntent::Idle);
        assert_eq!(
            state.narrative.events[0].kind().as_str(),
            EVENT_PROPOSAL_STALE
        );
    }

    #[test]
    fn an_unknown_kind_is_rejected_after_the_staleness_checks() {
        let mut state = state();
        let kind = KindId::new("not_a_proposal").expect("kind id");
        let envelope = envelope_with(&state, BeingIntent::Idle, state.meta.tick, kind);

        let Landed { outcome, .. } = land(&mut state, &envelope).expect("landed");
        assert_eq!(outcome.code(), INVALID_ARGUMENT);
        assert_eq!(
            state.narrative.events[0].kind().as_str(),
            EVENT_PROPOSAL_UNKNOWN_KIND
        );
    }

    #[test]
    fn a_payload_for_another_being_is_malformed() {
        let mut state = state();
        let other = id(EntityKind::Being, 2);
        state.society.beings.insert(
            other,
            Being {
                id: other,
                name: "Other".to_owned(),
                location: location_id(),
                hunger: BasisPoints::ZERO,
                energy: BasisPoints::ZERO,
                alive: true,
            },
        );
        let envelope = ProposalEnvelope::new(
            ProposalId::new("prop-2").expect("id"),
            state.meta.world_id,
            state.meta.tick,
            state.meta.tick,
            ContextHash::from_bytes(subject_fingerprint(&state, being_id()).expect("hash")),
            Source::Model,
            being_id(),
            KindId::new(PROPOSAL_KIND_BEING_ACTION).expect("kind"),
            Payload::new(BeingActionPayload::new(other, BeingIntent::Rest).to_bytes()),
        )
        .expect("envelope");

        let Landed { outcome, .. } = land(&mut state, &envelope).expect("landed");
        assert_eq!(outcome.code(), INVALID_ARGUMENT);
        assert_eq!(
            state.narrative.events[0].kind().as_str(),
            EVENT_PROPOSAL_MALFORMED
        );
        assert_eq!(state.society.intent_of(being_id()), BeingIntent::Idle);
    }

    #[test]
    fn a_proposal_for_another_world_is_refused_without_leaving_a_trace() {
        let mut state = state();
        let mut envelope = envelope(&state, BeingIntent::Idle);
        // 针对不同的世界 id 重建 envelope。
        envelope = ProposalEnvelope::new(
            envelope.proposal_id().clone(),
            WorldId::from_bytes([0x44; 16]),
            envelope.base_tick(),
            envelope.expires_at_tick(),
            envelope.context_hash(),
            envelope.source(),
            envelope.subject_id(),
            envelope.kind().clone(),
            envelope.payload().clone(),
        )
        .expect("envelope");

        let Landed {
            outcome, changes, ..
        } = land(&mut state, &envelope).expect("landed");
        assert_eq!(outcome.code(), PERMISSION_DENIED);
        assert!(changes.is_empty(), "a foreign proposal records nothing");
        assert!(state.narrative.events.is_empty());
    }

    #[test]
    fn a_rejection_for_a_vanished_subject_is_counted_but_not_recorded() {
        let mut state = state();
        let envelope = envelope(&state, BeingIntent::Idle);
        state.society = Society::default();

        let Landed {
            outcome, changes, ..
        } = land(&mut state, &envelope).expect("landed");
        assert_eq!(outcome.code(), STALE_PROPOSAL);
        assert!(changes.is_empty(), "no subject to attach the fact to");
        assert!(state.narrative.events.is_empty());
    }
}
