//! 玩家命令接入：一条已经决定的输入，在下一个 tick 的输入阶段变成事实。
//!
//! 命令与 proposal 共用同一条形态：先在当前世界上裁决，把结果与要写的
//! 变更集一起持有，等 [`crate::session::WorldSession::advance`] 在
//! [`world_domain::Stage::ValidateInputs`] 落地。区别只有三处：
//!
//! * 命令的作者是 [`SYSTEM_PLAYER_COMMAND`]，不是 proposal 接入通道；
//! * 命令的事件 actor 是 [`EventActor::User`]，因果链接是 [`CausedBy::Command`]；
//! * 命令的幂等键是 `command_id`，重复提交返回第一次的结果，不写第二条事实。
//!
//! # 裁决顺序
//!
//! 与 proposal 一样按固定顺序执行，第一个失败即胜出，因此同一份信封总是
//! 产生同一结果：
//!
//! 1. 命令指向另一个世界 → `PERMISSION_DENIED`，不记录任何事实；
//! 2. `issued_at_tick > 当前 tick` → `FUTURE_COMMAND`；
//! 3. `expected_revision != 当前 revision` → `STALE_COMMAND`（乐观并发）；
//! 4. `kind` 不是登记过的三种之一 → `UNKNOWN_COMMAND_KIND`；
//! 5. payload 无法按该 kind 解码 → `MALFORMED_COMMAND`；
//! 6. 领域校验失败（目标不存在、国库不足等）→ 该 kind 自己的拒绝码；
//! 7. 否则写入变更并追加 `command.accepted`。
//!
//! 重复提交的短路发生在会话里（与 proposal 的 `decided` 缓存同层），
//! 因为“这条命令是否已经裁决过”是会话状态，不是世界状态。

use world_domain::{
    BasisPoints, COMMAND_KIND_IMPROVE_PARCEL, COMMAND_KIND_ORDER_BEING,
    COMMAND_KIND_SET_CENSORSHIP, COMMAND_KIND_SET_CIVIL_LAW, COMMAND_KIND_SET_MARKET_TAX,
    COMMAND_KIND_SET_PARCEL_PRACTICE, COMMAND_KIND_TREASURY_GRANT, CausedBy, CivilLawField,
    CivilLawPayload, CommandEnvelope, CommandId, EventActor, ImproveParcelPayload, KindId, Money,
    OrderBeingPayload, Payload, SetCensorshipPayload, SetMarketTaxPayload,
    SetParcelPracticePayload, Stage, SystemId, Tick, TreasuryGrantPayload,
};

use crate::applier::{self, ApplyContext};
use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::ApplyError;
use crate::practice::ParcelPractice;
use crate::state::WorldState;

/// 玩家命令通道的标识符。
///
/// 与 proposal 接入通道一样，它 **不是** 已注册系统：不拥有 stage、节奏或
/// lens，只携带在输入阶段写 [`Mutation::SetBeingIntent`] 与
/// [`Mutation::SetMarketTaxRate`] 等变体的权限。
///
/// 已注册系统编号为 `1..=999`，非注册作者使用 `>= 1000`；`1000` 已被
/// proposal 接入占用 `1000`、AI 派生的随机数占用 `1001`（`world-ai`），所以玩家
/// 命令通道用 `1002`。三个编号都属于「作者身份」空间（`docs/05` §通道编号）。
pub const SYSTEM_PLAYER_COMMAND: SystemId = SystemId::new(1002);

/// 命令被玩家接受时，文明法改动的事件类型（R47）。
pub const EVENT_CIVIL_LAW_CHANGED: &str = "civil_law.changed";

/// 文明法的值越界（R47）。
pub const CIVIL_LAW_OUT_OF_RANGE: &str = "CIVIL_LAW_OUT_OF_RANGE";

/// 命令被接受时，区域审查级别改动的事件类型（R52）。
pub const EVENT_CENSORSHIP_CHANGED: &str = "information.censorship_changed";

/// 审查级别的值越界（R52）。
pub const CENSORSHIP_OUT_OF_RANGE: &str = "CENSORSHIP_OUT_OF_RANGE";

/// 命令被接受时，地块改良度改动的事件类型（R79）。
pub const EVENT_PARCEL_IMPROVED: &str = "parcel.improved";

/// 命令被接受时，地块水土保持措施改动的事件类型（R81）。
pub const EVENT_PARCEL_PRACTICE_CHANGED: &str = "parcel.practice_changed";

/// 目标地块不存在（R79）。
pub const UNKNOWN_PARCEL: &str = "UNKNOWN_PARCEL";

/// 地块措施代码未登记（R81）。
pub const INVALID_PRACTICE: &str = "INVALID_PRACTICE";

/// 世界里没有区域可以挂法律事实（R47）。
pub const UNKNOWN_REGION: &str = "UNKNOWN_REGION";

/// 命令被接受并落地时记录的事件类型。
pub const EVENT_COMMAND_ACCEPTED: &str = "command.accepted";

/// 命令被拒绝时记录的事件类型。
pub const EVENT_COMMAND_REJECTED: &str = "command.rejected";

/// 结果码与拒绝码复用 proposal 通道的定义：两个通道报告同一套词，
/// 调用方不必按通道分支解析。
pub use crate::proposal::{ACCEPTED, PERMISSION_DENIED};
/// 拒绝码：命令的 `issued_at_tick` 在会话当前 tick 之后。
pub const FUTURE_COMMAND: &str = "FUTURE_COMMAND";
/// 拒绝码：世界的修订号已经不是命令生成时的那个。
pub const STALE_COMMAND: &str = "STALE_COMMAND";
/// 拒绝码：`kind` 不在登记表里。
pub const UNKNOWN_COMMAND_KIND: &str = "UNKNOWN_COMMAND_KIND";
/// 拒绝码：payload 与该 kind 的定长布局不符。
pub const MALFORMED_COMMAND: &str = "MALFORMED_COMMAND";
/// 拒绝码：同一个 `command_id` 已经出现在注入的命令历史里（R60）。
///
/// 它只用于“新进程打开世界时从 `inputs/commands.wcin` 注入了历史”的会话：
/// 这条命令已经在这个世界里裁决过，重放它会让同一条输入再落地一次。
/// 同会话内的重复提交仍由 `decided_commands` 返回第一次的结果，不走这个码。
pub const DUPLICATE_COMMAND: &str = "DUPLICATE_COMMAND";

/// 拒绝码：目标地点没有挂牌的市场。
pub const UNKNOWN_MARKET: &str = "UNKNOWN_MARKET";
/// 拒绝码：目标人物不存在或不在此世界。
pub const UNKNOWN_BEING: &str = "UNKNOWN_BEING";
/// 拒绝码：意图编码未登记。
pub const UNKNOWN_INTENT: &str = "UNKNOWN_INTENT";
/// 拒绝码：国库余额不足以完成转移。
pub const TREASURY_INSUFFICIENT: &str = "TREASURY_INSUFFICIENT";
/// 拒绝码：金额溢出目标钱包或国库的可表示范围。
pub const AMOUNT_OVERFLOW: &str = "AMOUNT_OVERFLOW";

/// 审计事件载荷的 schema 版本。
const AUDIT_SCHEMA_VERSION: u8 = 1;
/// 审计事件载荷允许的最大字节数，防止一条命令把畸形字符串塞进归档。
const AUDIT_MAX_BYTES: usize = 512;

/// 一条命令的处置结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandOutcome {
    /// 变更已持有，将在下一个 tick 的输入阶段落地。
    Accepted {
        /// 命令的幂等键。
        command_id: CommandId,
        /// 命令种类标签。
        kind: String,
        /// 裁决发生的 tick（落地在它的下一个 tick）。
        decided_at_tick: Tick,
    },
    /// 命令被拒绝，世界没有任何改变。
    Rejected {
        /// 命令的幂等键。
        command_id: CommandId,
        /// 稳定的机器可读码。
        code: &'static str,
        /// 供日志使用的人类可读说明。绝不散列进状态。
        detail: String,
    },
}

impl CommandOutcome {
    /// 当命令被接受时返回 `true`。
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted { .. })
    }

    /// 把持久台账里的拒绝码文本映射回本模块的静态码。
    ///
    /// 台账格式不依赖本模块；未知文本回退到 `"REJECTED"`，绝不 panic。
    #[must_use]
    pub fn static_code(code: &str) -> &'static str {
        match code {
            PERMISSION_DENIED => PERMISSION_DENIED,
            FUTURE_COMMAND => FUTURE_COMMAND,
            STALE_COMMAND => STALE_COMMAND,
            UNKNOWN_COMMAND_KIND => UNKNOWN_COMMAND_KIND,
            MALFORMED_COMMAND => MALFORMED_COMMAND,
            DUPLICATE_COMMAND => DUPLICATE_COMMAND,
            UNKNOWN_MARKET => UNKNOWN_MARKET,
            UNKNOWN_BEING => UNKNOWN_BEING,
            UNKNOWN_INTENT => UNKNOWN_INTENT,
            TREASURY_INSUFFICIENT => TREASURY_INSUFFICIENT,
            AMOUNT_OVERFLOW => AMOUNT_OVERFLOW,
            CIVIL_LAW_OUT_OF_RANGE => CIVIL_LAW_OUT_OF_RANGE,
            CENSORSHIP_OUT_OF_RANGE => CENSORSHIP_OUT_OF_RANGE,
            UNKNOWN_REGION => UNKNOWN_REGION,
            UNKNOWN_PARCEL => UNKNOWN_PARCEL,
            _ => "REJECTED",
        }
    }

    /// 稳定结果码：[`ACCEPTED`] 或拒绝码。
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Accepted { .. } => ACCEPTED,
            Self::Rejected { code, .. } => code,
        }
    }
}

/// 裁决结果：结果本身与要落地的变更集。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    /// 返回给调用方的处置结果。
    pub outcome: CommandOutcome,
    /// 在下一个 tick 的输入阶段落地的变更；被拒绝时可能为空。
    pub changes: ChangeSet,
}

/// 在当前世界上裁决一条命令，不写任何东西。
///
/// # 错误
///
/// 只在审计事件无法构造（`kind` 或载荷超过长度上限）时返回
/// [`ApplyError::InvalidEvent`]；被拒绝的命令不是错误。
pub fn evaluate(state: &WorldState, envelope: &CommandEnvelope) -> Result<Decision, ApplyError> {
    let current = state.meta.tick;

    if envelope.world_id() != state.meta.world_id {
        return Ok(refuse(
            envelope,
            PERMISSION_DENIED,
            format!(
                "command targets world {} but this session owns {}",
                envelope.world_id(),
                state.meta.world_id
            ),
        ));
    }

    if envelope.issued_at_tick() > current {
        return Ok(refuse(
            envelope,
            FUTURE_COMMAND,
            format!(
                "command was issued at tick {} but the world is at tick {current}",
                envelope.issued_at_tick().get()
            ),
        ));
    }

    if envelope.expected_revision() != state.meta.revision {
        return Ok(refuse(
            envelope,
            STALE_COMMAND,
            format!(
                "command expects revision {} but the world is at revision {}",
                envelope.expected_revision().get(),
                state.meta.revision.get()
            ),
        ));
    }

    match envelope.kind().as_str() {
        COMMAND_KIND_SET_MARKET_TAX => evaluate_set_market_tax(state, envelope),
        COMMAND_KIND_TREASURY_GRANT => evaluate_treasury_grant(state, envelope),
        COMMAND_KIND_ORDER_BEING => evaluate_order_being(state, envelope),
        COMMAND_KIND_SET_CIVIL_LAW => evaluate_set_civil_law(state, envelope),
        COMMAND_KIND_SET_CENSORSHIP => evaluate_set_censorship(state, envelope),
        COMMAND_KIND_IMPROVE_PARCEL => evaluate_improve_parcel(state, envelope),
        COMMAND_KIND_SET_PARCEL_PRACTICE => evaluate_set_parcel_practice(state, envelope),
        other => Ok(refuse(
            envelope,
            UNKNOWN_COMMAND_KIND,
            format!("unknown command kind '{other}'"),
        )),
    }
}

/// 在当前 tick 的输入阶段应用一份已裁决的命令变更集。
///
/// # 错误
///
/// 当某次写入非法时，由 [`crate::applier::apply`] 返回 [`ApplyError`]。
pub(crate) fn land_command(state: &mut WorldState, changes: ChangeSet) -> Result<(), ApplyError> {
    if changes.is_empty() {
        return Ok(());
    }
    let context = ApplyContext::new(
        state.meta.tick,
        SYSTEM_PLAYER_COMMAND,
        Stage::ValidateInputs,
    );
    applier::apply(state, &changes, &context)?;
    Ok(())
}

/// 文明法改动事件的载荷：`[schema][旧法 25][新法 25]`（R47）。
///
/// 一条法律一个字节的规则编码 + 五个 `u32` + 一个 `i32`；新旧各一份，
/// 回放时不用再读状态就能解释「这条法律从什么改成什么」。
fn encode_civil_law(old: crate::rules::CivilLaw, new: crate::rules::CivilLaw) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + 2 * 25);
    out.push(1);
    for law in [old, new] {
        out.push(law.inheritance_rule.code());
        out.extend_from_slice(&law.adult_from_years.to_be_bytes());
        out.extend_from_slice(&law.spouse_max_age_gap.to_be_bytes());
        out.extend_from_slice(&law.max_marriages_per_day.to_be_bytes());
        out.extend_from_slice(&law.marry_to_years_male.to_be_bytes());
        out.extend_from_slice(&law.marry_to_years_female.to_be_bytes());
        out.extend_from_slice(&law.inheritance_tax_bp.get().to_be_bytes());
    }
    out
}

/// 改一条文明法（R47）：解码 → 改一个字段 → 整条校验 → 写变更与两条事实。
///
/// 法律不属于任何实体，所以事件主体挂在世界里的第一个区域上；世界没有区域时
/// 拒绝而不是编造一个主体。越界时走无主体的 [`refuse`]，与畸形载荷同一口径。
fn evaluate_set_civil_law(
    state: &WorldState,
    envelope: &CommandEnvelope,
) -> Result<Decision, ApplyError> {
    let Ok(payload) = CivilLawPayload::from_bytes(envelope.payload().as_bytes()) else {
        return Ok(refuse(
            envelope,
            MALFORMED_COMMAND,
            format!(
                "payload of {} bytes is not a set_civil_law payload",
                envelope.payload().len()
            ),
        ));
    };
    let old = state.rules.civil;
    let mut law = old;
    let value = payload.value();
    let as_u32 = |value: i64| u32::try_from(value).unwrap_or(u32::MAX);
    match payload.field() {
        CivilLawField::AdultFromYears => law.adult_from_years = as_u32(value),
        CivilLawField::SpouseMaxAgeGap => law.spouse_max_age_gap = as_u32(value),
        CivilLawField::MaxMarriagesPerDay => law.max_marriages_per_day = as_u32(value),
        CivilLawField::MarryToYearsMale => law.marry_to_years_male = as_u32(value),
        CivilLawField::MarryToYearsFemale => law.marry_to_years_female = as_u32(value),
        CivilLawField::InheritanceTaxBp => {
            law.inheritance_tax_bp =
                world_domain::BasisPoints::new(i32::try_from(value).unwrap_or(i32::MAX));
        }
        CivilLawField::InheritanceRule => {
            let Ok(code) = u8::try_from(value) else {
                return Ok(refuse(
                    envelope,
                    CIVIL_LAW_OUT_OF_RANGE,
                    format!("inheritance_rule={value} is not a registered rule"),
                ));
            };
            let Some(rule) = crate::rules::InheritanceRule::from_code(code) else {
                return Ok(refuse(
                    envelope,
                    CIVIL_LAW_OUT_OF_RANGE,
                    format!("inheritance_rule={value} is not a registered rule"),
                ));
            };
            law.inheritance_rule = rule;
        }
    }
    if let Err(defect) = law.validate() {
        return Ok(refuse(
            envelope,
            CIVIL_LAW_OUT_OF_RANGE,
            format!(
                "{}={} is outside what the law allows",
                defect.field, defect.value
            ),
        ));
    }
    let Some(region) = state.physical.regions.keys().next().copied() else {
        return Ok(refuse(
            envelope,
            UNKNOWN_REGION,
            "this world has no region to hang a law on".to_owned(),
        ));
    };

    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetCivilLaw { law });
    changes.push(Mutation::AppendEvent {
        draft: audit_draft(envelope, EVENT_COMMAND_ACCEPTED, region, None)?,
    });
    changes.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind_id(EVENT_CIVIL_LAW_CHANGED)?, EventActor::User, region)
            .with_payload(Payload::new(encode_civil_law(old, law)))
            .with_caused_by(CausedBy::Command(envelope.command_id().clone())),
    });
    Ok(Decision {
        outcome: accepted(envelope, state.meta.tick),
        changes,
    })
}

/// 改一个区域的审查级别（R52）：解码 → 校验区域与范围 → 写变更与两条事实。
///
/// 区域必须已经存在；范围表留在世界里（命令层只认 19 字节布局），越界一律
/// [`CENSORSHIP_OUT_OF_RANGE`]。事实载荷是旧/新两个 `u16`（4 字节），回放时
/// 不用再读状态就能解释「这个区域从多少改到多少」。
fn evaluate_set_censorship(
    state: &WorldState,
    envelope: &CommandEnvelope,
) -> Result<Decision, ApplyError> {
    let Ok(payload) = SetCensorshipPayload::from_bytes(envelope.payload().as_bytes()) else {
        return Ok(refuse(
            envelope,
            MALFORMED_COMMAND,
            format!(
                "payload of {} bytes is not a set_censorship payload",
                envelope.payload().len()
            ),
        ));
    };
    let region = payload.region();
    if !state.physical.regions.contains_key(&region) {
        return Ok(refuse_about(
            state,
            envelope,
            region,
            UNKNOWN_REGION,
            format!("region {region} does not exist"),
        ));
    }
    let level = payload.level_bp();
    if level > world_domain::MAX_CENSORSHIP_BP {
        return Ok(refuse(
            envelope,
            CENSORSHIP_OUT_OF_RANGE,
            format!("censorship_bp={level} is above 10000"),
        ));
    }
    let old = state.public_opinion.censorship_of(region);

    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetCensorship {
        region,
        level_bp: u32::from(level),
    });
    changes.push(Mutation::AppendEvent {
        draft: audit_draft(envelope, EVENT_COMMAND_ACCEPTED, region, None)?,
    });
    let mut payload = Vec::with_capacity(4);
    payload.extend_from_slice(&u16::try_from(old).unwrap_or(u16::MAX).to_le_bytes());
    payload.extend_from_slice(&level.to_le_bytes());
    changes.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind_id(EVENT_CENSORSHIP_CHANGED)?, EventActor::User, region)
            .with_payload(Payload::new(payload))
            .with_caused_by(CausedBy::Command(envelope.command_id().clone())),
    });
    Ok(Decision {
        outcome: accepted(envelope, state.meta.tick),
        changes,
    })
}

/// 改一块地的水土保持措施（R81）：解码 → 校验地块与代码 → 写变更与两条事实。
///
/// 事件载荷是旧/新两个 `u8`（3 字节含 schema），回放时不用再读状态就能解释
/// “这块地从什么措施改到什么措施”。措施与改良度是两项独立事实，本命令不动
/// `improved_bp`。
fn evaluate_set_parcel_practice(
    state: &WorldState,
    envelope: &CommandEnvelope,
) -> Result<Decision, ApplyError> {
    let Ok(payload) = SetParcelPracticePayload::from_bytes(envelope.payload().as_bytes()) else {
        return Ok(refuse(
            envelope,
            MALFORMED_COMMAND,
            format!(
                "payload of {} bytes is not a set_parcel_practice payload",
                envelope.payload().len()
            ),
        ));
    };
    let parcel = payload.parcel();
    if !state.material.parcels.contains_key(&parcel) {
        return Ok(refuse_about(
            state,
            envelope,
            parcel,
            UNKNOWN_PARCEL,
            format!("parcel {parcel} does not exist"),
        ));
    }
    let new = ParcelPractice::new(payload.practice());
    if !new.is_known() {
        return Ok(refuse_about(
            state,
            envelope,
            parcel,
            INVALID_PRACTICE,
            format!("practice code {} is not registered", payload.practice()),
        ));
    }
    let old = state.parcel_practices.practice_of(parcel);

    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetParcelPractice {
        id: parcel,
        practice: new,
    });
    changes.push(Mutation::AppendEvent {
        draft: audit_draft(envelope, EVENT_COMMAND_ACCEPTED, parcel, None)?,
    });
    let payload = vec![1, old.code(), new.code()];
    changes.push(Mutation::AppendEvent {
        draft: EventDraft::new(
            kind_id(EVENT_PARCEL_PRACTICE_CHANGED)?,
            EventActor::User,
            parcel,
        )
        .with_payload(Payload::new(payload))
        .with_caused_by(CausedBy::Command(envelope.command_id().clone())),
    });
    Ok(Decision {
        outcome: accepted(envelope, state.meta.tick),
        changes,
    })
}

/// 改一块地的水土保持改良度（R79）：解码 → 校验地块 → 写变更与两条事实。
///
/// 事件载荷是旧/新两个 `u16`（大端，5 字节含 schema），回放时不用再读状态
/// 就能解释“这块地从多少改到多少”。
fn evaluate_improve_parcel(
    state: &WorldState,
    envelope: &CommandEnvelope,
) -> Result<Decision, ApplyError> {
    let Ok(payload) = ImproveParcelPayload::from_bytes(envelope.payload().as_bytes()) else {
        return Ok(refuse(
            envelope,
            MALFORMED_COMMAND,
            format!(
                "payload of {} bytes is not an improve_parcel payload",
                envelope.payload().len()
            ),
        ));
    };
    let parcel = payload.parcel();
    let Some(current) = state.material.parcels.get(&parcel) else {
        return Ok(refuse_about(
            state,
            envelope,
            parcel,
            UNKNOWN_PARCEL,
            format!("parcel {parcel} does not exist"),
        ));
    };
    let old = current.improved_bp;
    let new = BasisPoints::new(i32::from(payload.improved_bp()));

    let mut changes = ChangeSet::new();
    changes.push(Mutation::ImproveParcel {
        id: parcel,
        improved_bp: new,
    });
    changes.push(Mutation::AppendEvent {
        draft: audit_draft(envelope, EVENT_COMMAND_ACCEPTED, parcel, None)?,
    });
    let mut payload = Vec::with_capacity(5);
    payload.push(1);
    payload.extend_from_slice(&u16::try_from(old.get()).unwrap_or(u16::MAX).to_be_bytes());
    payload.extend_from_slice(&u16::try_from(new.get()).unwrap_or(u16::MAX).to_be_bytes());
    changes.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind_id(EVENT_PARCEL_IMPROVED)?, EventActor::User, parcel)
            .with_payload(Payload::new(payload))
            .with_caused_by(CausedBy::Command(envelope.command_id().clone())),
    });
    Ok(Decision {
        outcome: accepted(envelope, state.meta.tick),
        changes,
    })
}

/// 设置市场税率：目标地点必须有已挂牌的市场。
fn evaluate_set_market_tax(
    state: &WorldState,
    envelope: &CommandEnvelope,
) -> Result<Decision, ApplyError> {
    let Ok(payload) = SetMarketTaxPayload::from_bytes(envelope.payload().as_bytes()) else {
        return Ok(refuse(
            envelope,
            MALFORMED_COMMAND,
            format!(
                "payload of {} bytes is not a set_market_tax payload",
                envelope.payload().len()
            ),
        ));
    };
    if !state.economy.markets.contains_key(&payload.location()) {
        return Ok(refuse_about(
            state,
            envelope,
            payload.location(),
            UNKNOWN_MARKET,
            format!("no market is chartered at {}", payload.location()),
        ));
    }

    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetMarketTaxRate {
        location: payload.location(),
        tax_bp: world_domain::BasisPoints::new(i32::from(payload.tax_bp())),
    });
    changes.push(Mutation::AppendEvent {
        draft: audit_draft(envelope, EVENT_COMMAND_ACCEPTED, payload.location(), None)?,
    });
    Ok(Decision {
        outcome: accepted(envelope, state.meta.tick),
        changes,
    })
}

/// 财政转移：国库扣款、目标钱包进账，两笔在同一变更集里，钱只搬运。
fn evaluate_treasury_grant(
    state: &WorldState,
    envelope: &CommandEnvelope,
) -> Result<Decision, ApplyError> {
    let Ok(payload) = TreasuryGrantPayload::from_bytes(envelope.payload().as_bytes()) else {
        return Ok(refuse(
            envelope,
            MALFORMED_COMMAND,
            format!(
                "payload of {} bytes is not a treasury_grant payload",
                envelope.payload().len()
            ),
        ));
    };
    let Some(_being) = state.society.beings.get(&payload.being()) else {
        return Ok(refuse(
            envelope,
            UNKNOWN_BEING,
            format!("no being {}", payload.being()),
        ));
    };
    let amount = Money::new(payload.amount());
    if state.polity.treasury < amount {
        return Ok(refuse_about(
            state,
            envelope,
            payload.being(),
            TREASURY_INSUFFICIENT,
            format!(
                "treasury holds {} but the grant is {}",
                state.polity.treasury.get(),
                payload.amount()
            ),
        ));
    }
    let purse = state
        .economy
        .purses
        .get(&payload.being())
        .copied()
        .unwrap_or(Money::ZERO);
    let Some(next_purse) = purse.checked_add(amount) else {
        return Ok(refuse_about(
            state,
            envelope,
            payload.being(),
            AMOUNT_OVERFLOW,
            format!(
                "purse {} cannot hold {} more",
                purse.get(),
                payload.amount()
            ),
        ));
    };

    let mut changes = ChangeSet::new();
    changes.push(Mutation::AddPolityTreasury {
        delta: Money::new(-payload.amount()),
    });
    // R51：看得见的拨款换一点合法性；遵从率与动荡度当场跟着派生，不等下一个日界。
    let next_legitimacy = state
        .polity
        .legitimacy_bp
        .saturating_add(crate::politics::legitimacy::GRANT_BONUS_BP)
        .min(crate::politics::legitimacy::MAX_BP);
    changes.push(Mutation::SetPolityStanding {
        legitimacy_bp: next_legitimacy,
        tax_compliance_bp: crate::politics::legitimacy::compliance_for(next_legitimacy),
        unrest_bp: crate::politics::legitimacy::unrest_for(next_legitimacy),
    });
    changes.push(Mutation::SetBeingPurse {
        id: payload.being(),
        value: next_purse,
    });
    changes.push(Mutation::AppendEvent {
        draft: audit_draft(envelope, EVENT_COMMAND_ACCEPTED, payload.being(), None)?,
    });
    Ok(Decision {
        outcome: accepted(envelope, state.meta.tick),
        changes,
    })
}

/// 行为指令：把 intent 写给一个活着的人。
fn evaluate_order_being(
    state: &WorldState,
    envelope: &CommandEnvelope,
) -> Result<Decision, ApplyError> {
    let Ok(payload) = OrderBeingPayload::from_bytes(envelope.payload().as_bytes()) else {
        return Ok(refuse(
            envelope,
            MALFORMED_COMMAND,
            format!(
                "payload of {} bytes is not an order_being payload",
                envelope.payload().len()
            ),
        ));
    };
    let Some(being) = state.society.beings.get(&payload.being()) else {
        return Ok(refuse(
            envelope,
            UNKNOWN_BEING,
            format!("no being {}", payload.being()),
        ));
    };
    if !being.alive {
        return Ok(refuse_about(
            state,
            envelope,
            payload.being(),
            UNKNOWN_BEING,
            format!("being {} is dead", payload.being()),
        ));
    }
    let Some(intent) = world_domain::BeingIntent::from_code(payload.intent()) else {
        return Ok(refuse_about(
            state,
            envelope,
            payload.being(),
            UNKNOWN_INTENT,
            format!("intent code {} is not registered", payload.intent()),
        ));
    };

    let mut changes = ChangeSet::new();
    changes.push(Mutation::SetBeingIntent {
        id: payload.being(),
        intent,
    });
    changes.push(Mutation::AppendEvent {
        draft: audit_draft(envelope, EVENT_COMMAND_ACCEPTED, payload.being(), None)?,
    });
    Ok(Decision {
        outcome: accepted(envelope, state.meta.tick),
        changes,
    })
}

/// 构造一个被接受的结果。
fn accepted(envelope: &CommandEnvelope, tick: Tick) -> CommandOutcome {
    CommandOutcome::Accepted {
        command_id: envelope.command_id().clone(),
        kind: envelope.kind().as_str().to_owned(),
        decided_at_tick: tick,
    }
}

/// 构造一个拒绝结果，不记录事实。
///
/// 顶层拒绝（世界不符、未来 tick、陈旧修订、未知种类、畸形载荷）发生在
/// 目标被解出之前，因此没有可寻址的主体；这些拒绝只体现在返回码与
/// 会话计数器里。带主体的领域拒绝走 [`refuse_about`]。
fn refuse(envelope: &CommandEnvelope, code: &'static str, detail: String) -> Decision {
    Decision {
        outcome: CommandOutcome::Rejected {
            command_id: envelope.command_id().clone(),
            code,
            detail,
        },
        changes: ChangeSet::new(),
    }
}

/// 构造一个拒绝结果，并在主体仍是世界中可寻址的实体时记录一条事实。
///
/// 未知实体本身没有主体可挂，所以那种拒绝不写事件；这与 proposal 的
/// `refuse` 完全一致——关于一个状态从未听说过的实体的事件是悬空事实。
fn refuse_about(
    state: &WorldState,
    envelope: &CommandEnvelope,
    subject: world_domain::EntityId,
    code: &'static str,
    detail: String,
) -> Decision {
    let mut changes = ChangeSet::new();
    if state.has_entity(subject)
        && let Ok(draft) = audit_draft(envelope, EVENT_COMMAND_REJECTED, subject, Some(code))
    {
        changes.push(Mutation::AppendEvent { draft });
    }
    Decision {
        outcome: CommandOutcome::Rejected {
            command_id: envelope.command_id().clone(),
            code,
            detail,
        },
        changes,
    }
}

/// 构造审计事件：主体取自命令本身（市场地点、人物）。
fn audit_draft(
    envelope: &CommandEnvelope,
    kind: &'static str,
    subject: world_domain::EntityId,
    code: Option<&'static str>,
) -> Result<EventDraft, ApplyError> {
    Ok(EventDraft::new(kind_id(kind)?, EventActor::User, subject)
        .with_payload(audit_payload(envelope, code)?)
        .with_caused_by(CausedBy::Command(envelope.command_id().clone())))
}

/// 把 `kind` 文本转成事件种类。
fn kind_id(kind: &'static str) -> Result<KindId, ApplyError> {
    KindId::new(kind).map_err(|source| ApplyError::InvalidEvent {
        detail: source.to_string(),
    })
}

/// 审计载荷：`[schema][kind_len u8][kind][command_id_len u16][command_id][code]`。
///
/// `code` 为空表示接受；否则是拒绝码。长度上限把畸形字符串挡在归档之外。
fn audit_payload(
    envelope: &CommandEnvelope,
    code: Option<&'static str>,
) -> Result<Payload, ApplyError> {
    let kind = envelope.kind().as_str().as_bytes();
    let command = envelope.command_id().as_str().as_bytes();
    let code = code.unwrap_or("").as_bytes();
    let total = 1 + 1 + kind.len() + 2 + command.len() + code.len();
    if kind.len() > u8::MAX as usize || command.len() > u16::MAX as usize || total > AUDIT_MAX_BYTES
    {
        return Err(ApplyError::InvalidEvent {
            detail: format!("audit payload of {total} bytes exceeds {AUDIT_MAX_BYTES}"),
        });
    }
    let mut out = Vec::with_capacity(total);
    out.push(AUDIT_SCHEMA_VERSION);
    out.push(u8::try_from(kind.len()).unwrap_or(u8::MAX));
    out.extend_from_slice(kind);
    let command_len = u16::try_from(command.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&command_len.to_be_bytes());
    out.extend_from_slice(command);
    out.extend_from_slice(code);
    Ok(Payload::new(out))
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Grams, Money, Revision, Source, WorldId};

    use super::*;
    use crate::state::{Being, Location, Market, Region};

    fn id(kind: EntityKind, counter: u128) -> world_domain::EntityId {
        world_domain::EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn region_id() -> world_domain::EntityId {
        id(EntityKind::Region, 1)
    }

    fn location_id() -> world_domain::EntityId {
        id(EntityKind::Location, 1)
    }

    fn being_id() -> world_domain::EntityId {
        id(EntityKind::Being, 1)
    }

    fn parcel_id() -> world_domain::EntityId {
        id(EntityKind::Parcel, 1)
    }

    fn world_id() -> WorldId {
        WorldId::from_bytes([0x44; 16])
    }

    fn state() -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_id = world_id();
        state.meta.name = "command-test".to_owned();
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
        state.economy.markets.insert(
            location_id(),
            Market::with_tax(location_id(), BasisPoints::new(500)),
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
        state.material.parcels.insert(
            parcel_id(),
            crate::material::Parcel {
                id: parcel_id(),
                location: location_id(),
                kind: crate::material::ParcelKind::ARABLE,
                area_bp: BasisPoints::new(1_000),
                holder: None,
                rent_bp: BasisPoints::new(0),
                improved_bp: BasisPoints::new(0),
                arrears_days: 0,
            },
        );
        state
    }

    fn envelope(state: &WorldState, kind: &str, payload: Vec<u8>) -> CommandEnvelope {
        CommandEnvelope::new(
            CommandId::new("cmd-1").expect("id"),
            state.meta.world_id,
            state.meta.revision,
            state.meta.tick,
            Source::User,
            KindId::new(kind).expect("kind"),
            Payload::new(payload),
        )
    }

    #[test]
    fn a_tax_command_writes_the_rate_and_an_audit_fact() {
        let state = state();
        let envelope = envelope(
            &state,
            COMMAND_KIND_SET_MARKET_TAX,
            SetMarketTaxPayload::new(location_id(), 800)
                .to_bytes()
                .to_vec(),
        );
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert!(decision.outcome.is_accepted());
        assert_eq!(decision.changes.len(), 2);
        assert!(matches!(
            &decision.changes.as_slice()[0],
            Mutation::SetMarketTaxRate { location, tax_bp }
                if *location == location_id() && tax_bp.get() == 800
        ));
    }

    #[test]
    fn a_grant_moves_money_out_of_the_treasury() {
        let mut state = state();
        state.polity.treasury = Money::new(1_000);
        let envelope = envelope(
            &state,
            COMMAND_KIND_TREASURY_GRANT,
            TreasuryGrantPayload::new(being_id(), 250)
                .to_bytes()
                .to_vec(),
        );
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert!(decision.outcome.is_accepted());
        // 国库扣款 + 钱袋进账 + 审计事件 + R51 的合法性加分。
        assert_eq!(decision.changes.len(), 4);
        assert!(decision.changes.iter().any(|mutation| matches!(
            mutation,
            Mutation::SetPolityStanding {
                legitimacy_bp: 5_100,
                ..
            }
        )));
    }

    #[test]
    fn a_grant_beyond_the_treasury_is_refused() {
        let mut state = state();
        state.polity.treasury = Money::new(100);
        let envelope = envelope(
            &state,
            COMMAND_KIND_TREASURY_GRANT,
            TreasuryGrantPayload::new(being_id(), 250)
                .to_bytes()
                .to_vec(),
        );
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert_eq!(decision.outcome.code(), TREASURY_INSUFFICIENT);
    }

    #[test]
    fn an_order_writes_the_intent() {
        let state = state();
        let envelope = envelope(
            &state,
            COMMAND_KIND_ORDER_BEING,
            OrderBeingPayload::new(being_id(), 1).to_bytes().to_vec(),
        );
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert!(decision.outcome.is_accepted());
        assert!(matches!(
            &decision.changes.as_slice()[0],
            Mutation::SetBeingIntent { id, intent }
                if *id == being_id() && *intent == world_domain::BeingIntent::Forage
        ));
    }

    #[test]
    fn a_foreign_world_is_denied_before_anything_else() {
        let mut state = state();
        let envelope = envelope(
            &state,
            COMMAND_KIND_ORDER_BEING,
            OrderBeingPayload::new(being_id(), 1).to_bytes().to_vec(),
        );
        state.meta.world_id = WorldId::from_bytes([0x55; 16]);
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert_eq!(decision.outcome.code(), PERMISSION_DENIED);
        assert!(decision.changes.is_empty());
    }

    #[test]
    fn a_future_command_is_refused() {
        let state = state();
        let envelope = CommandEnvelope::new(
            CommandId::new("cmd-2").expect("id"),
            state.meta.world_id,
            state.meta.revision,
            Tick::new(10),
            Source::User,
            KindId::new(COMMAND_KIND_ORDER_BEING).expect("kind"),
            Payload::new(OrderBeingPayload::new(being_id(), 1).to_bytes().to_vec()),
        );
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert_eq!(decision.outcome.code(), FUTURE_COMMAND);
    }

    #[test]
    fn a_stale_revision_is_refused() {
        let state = state();
        let envelope = CommandEnvelope::new(
            CommandId::new("cmd-3").expect("id"),
            state.meta.world_id,
            Revision::new(state.meta.revision.get() + 1),
            state.meta.tick,
            Source::User,
            KindId::new(COMMAND_KIND_ORDER_BEING).expect("kind"),
            Payload::new(OrderBeingPayload::new(being_id(), 1).to_bytes().to_vec()),
        );
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert_eq!(decision.outcome.code(), STALE_COMMAND);
    }

    #[test]
    fn an_unknown_kind_and_a_malformed_payload_are_refused() {
        let state = state();
        let unknown = envelope(&state, "no_such_command", Vec::new());
        assert_eq!(
            evaluate(&state, &unknown)
                .expect("evaluates")
                .outcome
                .code(),
            UNKNOWN_COMMAND_KIND
        );
        let malformed = envelope(&state, COMMAND_KIND_ORDER_BEING, vec![1, 2, 3]);
        assert_eq!(
            evaluate(&state, &malformed)
                .expect("evaluates")
                .outcome
                .code(),
            MALFORMED_COMMAND
        );
    }

    #[test]
    fn an_unknown_market_and_a_dead_being_are_refused_by_their_own_codes() {
        let mut state = state();
        state.economy.markets.clear();
        let tax = envelope(
            &state,
            COMMAND_KIND_SET_MARKET_TAX,
            SetMarketTaxPayload::new(location_id(), 800)
                .to_bytes()
                .to_vec(),
        );
        assert_eq!(
            evaluate(&state, &tax).expect("evaluates").outcome.code(),
            UNKNOWN_MARKET
        );

        state.economy.markets.insert(
            location_id(),
            Market::with_tax(location_id(), BasisPoints::new(500)),
        );
        if let Some(being) = state.society.beings.get_mut(&being_id()) {
            being.alive = false;
        }
        let order = envelope(
            &state,
            COMMAND_KIND_ORDER_BEING,
            OrderBeingPayload::new(being_id(), 1).to_bytes().to_vec(),
        );
        assert_eq!(
            evaluate(&state, &order).expect("evaluates").outcome.code(),
            UNKNOWN_BEING
        );
    }

    #[test]
    fn the_audit_payload_carries_the_command_id_and_the_code() {
        let state = state();
        let envelope = envelope(
            &state,
            COMMAND_KIND_ORDER_BEING,
            OrderBeingPayload::new(being_id(), 1).to_bytes().to_vec(),
        );
        let payload = audit_payload(&envelope, Some(STALE_COMMAND)).expect("payload");
        let bytes = payload.as_bytes();
        assert_eq!(bytes[0], AUDIT_SCHEMA_VERSION);
        let kind_len = usize::from(bytes[1]);
        let kind = core::str::from_utf8(&bytes[2..2 + kind_len]).expect("utf8");
        assert_eq!(kind, COMMAND_KIND_ORDER_BEING);
        let rest = &bytes[2 + kind_len..];
        let command_len = usize::from(u16::from_be_bytes([rest[0], rest[1]]));
        let command = core::str::from_utf8(&rest[2..2 + command_len]).expect("utf8");
        assert_eq!(command, "cmd-1");
        let code = core::str::from_utf8(&rest[2 + command_len..]).expect("utf8");
        assert_eq!(code, STALE_COMMAND);
    }

    #[test]
    fn a_civil_law_command_writes_the_field_and_two_facts() {
        let state = state();
        let envelope = envelope(
            &state,
            COMMAND_KIND_SET_CIVIL_LAW,
            CivilLawPayload::new(CivilLawField::InheritanceTaxBp, 500)
                .to_bytes()
                .to_vec(),
        );
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert!(decision.outcome.is_accepted());
        assert_eq!(decision.changes.len(), 3);
        assert!(matches!(
            &decision.changes.as_slice()[0],
            Mutation::SetCivilLaw { law } if law.inheritance_tax_bp.get() == 500
        ));
        assert!(matches!(
            &decision.changes.as_slice()[1],
            Mutation::AppendEvent { draft } if draft.kind.as_str() == EVENT_COMMAND_ACCEPTED
        ));
        assert!(matches!(
            &decision.changes.as_slice()[2],
            Mutation::AppendEvent { draft } if draft.kind.as_str() == EVENT_CIVIL_LAW_CHANGED
        ));
    }

    #[test]
    fn a_civil_law_value_outside_the_range_is_refused() {
        let state = state();
        let envelope = envelope(
            &state,
            COMMAND_KIND_SET_CIVIL_LAW,
            CivilLawPayload::new(CivilLawField::AdultFromYears, 5)
                .to_bytes()
                .to_vec(),
        );
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert_eq!(decision.outcome.code(), CIVIL_LAW_OUT_OF_RANGE);
        assert!(decision.changes.is_empty());
    }

    #[test]
    fn an_unknown_civil_law_field_code_is_malformed() {
        let state = state();
        let mut bytes = CivilLawPayload::new(CivilLawField::InheritanceTaxBp, 0)
            .to_bytes()
            .to_vec();
        bytes[1] = 200;
        let envelope = envelope(&state, COMMAND_KIND_SET_CIVIL_LAW, bytes);
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert_eq!(decision.outcome.code(), MALFORMED_COMMAND);
    }

    #[test]
    fn the_inheritance_rule_is_selected_by_code() {
        let state = state();
        let envelope = envelope(
            &state,
            COMMAND_KIND_SET_CIVIL_LAW,
            CivilLawPayload::new(CivilLawField::InheritanceRule, 2)
                .to_bytes()
                .to_vec(),
        );
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert!(decision.outcome.is_accepted());
        assert!(matches!(
            &decision.changes.as_slice()[0],
            Mutation::SetCivilLaw { law }
                if law.inheritance_rule == crate::rules::InheritanceRule::EqualSplit
        ));
    }

    #[test]
    fn an_illegal_civil_law_is_refused_again_when_it_lands() {
        let mut state = state();
        let mut changes = ChangeSet::new();
        changes.push(Mutation::SetCivilLaw {
            law: crate::rules::CivilLaw {
                adult_from_years: 12,
                ..crate::rules::CivilLaw::default()
            },
        });
        let context = ApplyContext::new(
            state.meta.tick,
            SYSTEM_PLAYER_COMMAND,
            Stage::ValidateInputs,
        );
        let error = crate::applier::apply(&mut state, &changes, &context).expect_err("rejected");
        assert!(matches!(
            error,
            ApplyError::CivilLawOutOfRange {
                field: "adult_from_years",
                value: 12
            }
        ));
        assert_eq!(
            state.rules.civil.adult_from_years,
            crate::rules::CivilLaw::default().adult_from_years,
            "被拒绝的法律不得留下任何改动"
        );
    }

    #[test]
    fn an_improve_parcel_command_writes_the_improvement_and_an_audit_fact() {
        let state = state();
        let envelope = envelope(
            &state,
            COMMAND_KIND_IMPROVE_PARCEL,
            ImproveParcelPayload::new(parcel_id(), 10_000)
                .to_bytes()
                .to_vec(),
        );
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert!(decision.outcome.is_accepted());
        assert_eq!(decision.changes.len(), 3);
        assert!(matches!(
            &decision.changes.as_slice()[0],
            Mutation::ImproveParcel { id, improved_bp }
                if *id == parcel_id() && improved_bp.get() == 10_000
        ));
        assert!(matches!(
            &decision.changes.as_slice()[1],
            Mutation::AppendEvent { draft } if draft.kind.as_str() == EVENT_COMMAND_ACCEPTED
        ));
        assert!(matches!(
            &decision.changes.as_slice()[2],
            Mutation::AppendEvent { draft }
                if draft.kind.as_str() == EVENT_PARCEL_IMPROVED
                    && draft.payload.as_bytes() == [1, 0, 0, 39, 16]
        ));
    }

    #[test]
    fn an_improve_parcel_command_for_an_unknown_parcel_is_refused() {
        let state = state();
        let envelope = envelope(
            &state,
            COMMAND_KIND_IMPROVE_PARCEL,
            ImproveParcelPayload::new(id(EntityKind::Parcel, 99), 5_000)
                .to_bytes()
                .to_vec(),
        );
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert_eq!(decision.outcome.code(), UNKNOWN_PARCEL);
        assert!(decision.changes.is_empty());
    }

    #[test]
    fn a_set_parcel_practice_command_writes_the_practice_and_an_audit_fact() {
        let state = state();
        let envelope = envelope(
            &state,
            COMMAND_KIND_SET_PARCEL_PRACTICE,
            SetParcelPracticePayload::new(parcel_id(), ParcelPractice::CONTOUR.code())
                .to_bytes()
                .to_vec(),
        );
        let decision = evaluate(&state, &envelope).expect("evaluates");
        assert!(decision.outcome.is_accepted());
        assert_eq!(decision.changes.len(), 3);
        assert!(matches!(
            &decision.changes.as_slice()[0],
            Mutation::SetParcelPractice { id, practice }
                if *id == parcel_id() && *practice == ParcelPractice::CONTOUR
        ));
        assert!(matches!(
            &decision.changes.as_slice()[1],
            Mutation::AppendEvent { draft } if draft.kind.as_str() == EVENT_COMMAND_ACCEPTED
        ));
        assert!(matches!(
            &decision.changes.as_slice()[2],
            Mutation::AppendEvent { draft }
                if draft.kind.as_str() == EVENT_PARCEL_PRACTICE_CHANGED
                    && draft.payload.as_bytes() == [1, 0, 1]
        ));
    }

    #[test]
    fn a_set_parcel_practice_for_an_unknown_parcel_or_code_is_refused() {
        let state = state();
        let unknown = envelope(
            &state,
            COMMAND_KIND_SET_PARCEL_PRACTICE,
            SetParcelPracticePayload::new(id(EntityKind::Parcel, 99), 1)
                .to_bytes()
                .to_vec(),
        );
        let decision = evaluate(&state, &unknown).expect("evaluates");
        assert_eq!(decision.outcome.code(), UNKNOWN_PARCEL);
        assert!(decision.changes.is_empty());

        let bad_code = envelope(
            &state,
            COMMAND_KIND_SET_PARCEL_PRACTICE,
            SetParcelPracticePayload::new(parcel_id(), 2)
                .to_bytes()
                .to_vec(),
        );
        let decision = evaluate(&state, &bad_code).expect("evaluates");
        assert_eq!(decision.outcome.code(), INVALID_PRACTICE);
        assert_eq!(decision.changes.len(), 1);
        assert!(matches!(
            &decision.changes.as_slice()[0],
            Mutation::AppendEvent { draft } if draft.kind.as_str() == EVENT_COMMAND_REJECTED
        ));
    }
}
