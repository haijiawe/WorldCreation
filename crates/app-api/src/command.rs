//! 玩家命令的应用层入口。
//!
//! 这一层只做三件事：把 JSON 请求翻译成定长 payload、构造信封、把会话的
//! 裁决回报成 JSON。领域校验、落地与审计全部在 `world-sim`，这里不复制规则。
//!
//! 命令 ID 由调用方提供而不是服务端生成：重试同一个 ID 就是重试同一条命令，
//! 会话会直接返回上一次的结果（`docs/05` 的幂等要求）。

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use world_domain::{
    BeingIntent, COMMAND_KIND_IMPROVE_PARCEL, COMMAND_KIND_ORDER_BEING,
    COMMAND_KIND_SET_CENSORSHIP, COMMAND_KIND_SET_CIVIL_LAW, COMMAND_KIND_SET_MARKET_TAX,
    COMMAND_KIND_SET_PARCEL_PRACTICE, COMMAND_KIND_TREASURY_GRANT, CivilLawField, CivilLawPayload,
    CommandEnvelope, CommandId, EntityId, ImproveParcelPayload, KindId, MAX_IMPROVED_BP,
    MAX_TAX_BP, OrderBeingPayload, Payload, Revision, SetCensorshipPayload, SetMarketTaxPayload,
    SetParcelPracticePayload, Source, TreasuryGrantPayload,
};
use world_sim::{CommandOutcome, ParcelPractice, WorldSession};
use world_store::saves::SaveSink;
use world_store::{
    CommandActorLog, CommandActorRecord, CommandLog, DecisionLog, DecisionLogError, InputLogError,
};

use crate::access::Identity;
use crate::error::ApiError;

/// 一条玩家命令的 JSON 请求。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerCommandRequest {
    /// 目标世界的十六进制 ID，必须与会话一致。
    pub world_id: String,
    /// 调用方生成的幂等键；重试必须复用同一个值。
    pub command_id: String,
    /// 可选：命令基于的世界版本。缺省按提交时的版本处理。
    #[serde(default)]
    pub expected_revision: Option<u64>,
    /// `set_market_tax` / `treasury_grant` / `order_being` / `set_civil_law` /
    /// `set_censorship` / `improve_parcel`。
    pub kind: String,
    /// `set_market_tax` 的市场地点（地点 ID）。
    #[serde(default)]
    pub location: Option<String>,
    /// `set_censorship` 的目标区域（区域 ID，R52）。
    #[serde(default)]
    pub region: Option<String>,
    /// `set_censorship` 的新审查级别，万分比（R52）。
    #[serde(default)]
    pub censorship_bp: Option<u16>,
    /// `improve_parcel` 的目标地块（地块 ID，R79）。
    #[serde(default)]
    pub parcel: Option<String>,
    /// `improve_parcel` 的新改良度，万分比（R79）。
    #[serde(default)]
    pub improved_bp: Option<u16>,
    /// `set_parcel_practice` 的措施名：`generic` / `contour`（R81）。
    #[serde(default)]
    pub practice: Option<String>,
    /// `set_market_tax` 的新税率，万分比。
    #[serde(default)]
    pub tax_bp: Option<u16>,
    /// `treasury_grant` / `order_being` 的目标人物。
    #[serde(default)]
    pub being: Option<String>,
    /// `treasury_grant` 的金额，必须为正。
    #[serde(default)]
    pub amount: Option<i64>,
    /// `order_being` 的意图：idle / forage / rest / move / socialize。
    #[serde(default)]
    pub intent: Option<String>,
    /// `set_civil_law` 的字段名，见 [`CivilLawField::name`]（R47）。
    #[serde(default)]
    pub field: Option<String>,
    /// `set_civil_law` 的新值；`inheritance_rule` 用编号 0/1/2（R47）。
    #[serde(default)]
    pub value: Option<i64>,
}

/// 命令裁决的回报。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlayerCommandResult {
    /// 回声：调用方提供的幂等键。
    pub command_id: String,
    /// 回声：命令类型。
    pub kind: String,
    /// `ACCEPTED` 或某个拒绝码。
    pub code: String,
    /// 是否接受。
    pub accepted: bool,
    /// 拒绝时的可读说明。
    pub detail: String,
    /// 提交时世界的 tick。
    pub tick: u64,
    /// 提交时世界的 revision。
    pub revision: u64,
    /// 会话累计接受的命令数。
    pub commands_applied: u64,
    /// 会话累计拒绝的命令数。
    pub commands_rejected: u64,
}

fn invalid(message: String, correlation_id: &str) -> ApiError {
    ApiError::invalid_argument(message, correlation_id)
}

fn entity(text: Option<&str>, field: &str, correlation_id: &str) -> Result<EntityId, ApiError> {
    let text = text.ok_or_else(|| {
        invalid(
            format!("{field} is required for this command kind"),
            correlation_id,
        )
    })?;
    EntityId::from_base32(text)
        .map_err(|error| invalid(format!("{field}: {error}"), correlation_id))
}

fn payload_for(
    request: &PlayerCommandRequest,
    correlation_id: &str,
) -> Result<(String, Vec<u8>), ApiError> {
    match request.kind.as_str() {
        COMMAND_KIND_SET_MARKET_TAX => {
            let location = entity(request.location.as_deref(), "location", correlation_id)?;
            let tax_bp = request.tax_bp.ok_or_else(|| {
                invalid(
                    "tax_bp is required for set_market_tax".to_owned(),
                    correlation_id,
                )
            })?;
            if tax_bp > MAX_TAX_BP {
                return Err(invalid(
                    format!("tax_bp must be at most {MAX_TAX_BP}"),
                    correlation_id,
                ));
            }
            Ok((
                COMMAND_KIND_SET_MARKET_TAX.to_owned(),
                SetMarketTaxPayload::new(location, tax_bp)
                    .to_bytes()
                    .to_vec(),
            ))
        }
        COMMAND_KIND_TREASURY_GRANT => {
            let being = entity(request.being.as_deref(), "being", correlation_id)?;
            let amount = request.amount.ok_or_else(|| {
                invalid(
                    "amount is required for treasury_grant".to_owned(),
                    correlation_id,
                )
            })?;
            Ok((
                COMMAND_KIND_TREASURY_GRANT.to_owned(),
                TreasuryGrantPayload::new(being, amount).to_bytes().to_vec(),
            ))
        }
        COMMAND_KIND_ORDER_BEING => {
            let being = entity(request.being.as_deref(), "being", correlation_id)?;
            let text = request.intent.as_deref().ok_or_else(|| {
                invalid(
                    "intent is required for order_being".to_owned(),
                    correlation_id,
                )
            })?;
            let intent = BeingIntent::parse(text).ok_or_else(|| {
                invalid(
                    format!(
                        "unknown intent {text}; expected one of idle/forage/rest/move/socialize"
                    ),
                    correlation_id,
                )
            })?;
            Ok((
                COMMAND_KIND_ORDER_BEING.to_owned(),
                OrderBeingPayload::new(being, intent.code())
                    .to_bytes()
                    .to_vec(),
            ))
        }
        COMMAND_KIND_SET_CIVIL_LAW => {
            let text = request.field.as_deref().ok_or_else(|| {
                invalid(
                    "field is required for set_civil_law".to_owned(),
                    correlation_id,
                )
            })?;
            let field = CivilLawField::from_name(text).ok_or_else(|| {
                invalid(format!("unknown civil-law field {text}"), correlation_id)
            })?;
            let value = request.value.ok_or_else(|| {
                invalid(
                    "value is required for set_civil_law".to_owned(),
                    correlation_id,
                )
            })?;
            Ok((
                COMMAND_KIND_SET_CIVIL_LAW.to_owned(),
                CivilLawPayload::new(field, value).to_bytes().to_vec(),
            ))
        }
        COMMAND_KIND_SET_CENSORSHIP => {
            let region = entity(request.region.as_deref(), "region", correlation_id)?;
            let level = request.censorship_bp.ok_or_else(|| {
                invalid(
                    "censorship_bp is required for set_censorship".to_owned(),
                    correlation_id,
                )
            })?;
            Ok((
                COMMAND_KIND_SET_CENSORSHIP.to_owned(),
                SetCensorshipPayload::new(region, level).to_bytes().to_vec(),
            ))
        }
        COMMAND_KIND_IMPROVE_PARCEL => {
            let parcel = entity(request.parcel.as_deref(), "parcel", correlation_id)?;
            let improved_bp = request.improved_bp.ok_or_else(|| {
                invalid(
                    "improved_bp is required for improve_parcel".to_owned(),
                    correlation_id,
                )
            })?;
            if improved_bp > MAX_IMPROVED_BP {
                return Err(invalid(
                    format!("improved_bp must be at most {MAX_IMPROVED_BP}"),
                    correlation_id,
                ));
            }
            Ok((
                COMMAND_KIND_IMPROVE_PARCEL.to_owned(),
                ImproveParcelPayload::new(parcel, improved_bp)
                    .to_bytes()
                    .to_vec(),
            ))
        }
        COMMAND_KIND_SET_PARCEL_PRACTICE => {
            let parcel = entity(request.parcel.as_deref(), "parcel", correlation_id)?;
            let name = request.practice.as_deref().ok_or_else(|| {
                invalid(
                    "practice is required for set_parcel_practice".to_owned(),
                    correlation_id,
                )
            })?;
            let practice = ParcelPractice::from_name(name).ok_or_else(|| {
                invalid(
                    format!("practice must be generic or contour, found '{name}'"),
                    correlation_id,
                )
            })?;
            Ok((
                COMMAND_KIND_SET_PARCEL_PRACTICE.to_owned(),
                SetParcelPracticePayload::new(parcel, practice.code())
                    .to_bytes()
                    .to_vec(),
            ))
        }
        other => Err(invalid(
            format!("unknown command kind {other}"),
            correlation_id,
        )),
    }
}

/// 提交一条玩家命令并返回裁决。
///
/// 命令只在下一个 tick 落地：这里报 `ACCEPTED` 表示"已排队且通过校验"，
/// 世界状态要到 `advance` 之后才改变。
///
/// 这是没有世界目录的旧入口：身份取进程级 `WORLD_ACCESS_ROLE` / `WORLD_ACCESS_USER`，
/// 不写提交者审计。需要每用户认证与审计的调用方必须走
/// [`submit_player_command_authenticated`]。
pub fn submit_player_command<S: SaveSink>(
    session: &mut WorldSession<S>,
    request: &PlayerCommandRequest,
    correlation_id: &str,
) -> Result<PlayerCommandResult, ApiError> {
    let identity = crate::access::current_identity();
    submit_player_command_identity(&identity, session, request, correlation_id)
}

/// 用显式角色提交一条玩家命令；公开入口从环境变量取角色。
///
/// `observer` 在解析任何请求字段之前就被拒绝，因此不会留下任何痕迹。
#[cfg(test)]
pub(crate) fn submit_player_command_as<S: SaveSink>(
    role: crate::access::Role,
    session: &mut WorldSession<S>,
    request: &PlayerCommandRequest,
    correlation_id: &str,
) -> Result<PlayerCommandResult, ApiError> {
    submit_player_command_identity(
        &Identity::legacy_named("local", role),
        session,
        request,
        correlation_id,
    )
}

/// 用已解析身份提交，并把“谁提交了什么”追加到 `inputs/commands.actors`。
///
/// 拒绝也记审计：observer 的尝试、未知实体、非法 payload 都会留下一条
/// `accepted=false` 的记录。审计按 `command_id` 去重，重试不会覆盖第一次的事实。
/// 审计写失败时整次提交失败，且不返回 `ACCEPTED`——不能出现“世界改了但没有审计”；
/// 本会话刚裁决的命令会被撤回队列与历史（R68），同 id 可以在修复故障后重试。
///
/// # Errors
///
/// 越权返回 `PermissionDenied`；请求字段非法返回 `InvalidArgument`；审计写失败返回
/// `Internal`。
pub fn submit_player_command_authenticated<S: SaveSink>(
    world_root: &Path,
    identity: &Identity,
    session: &mut WorldSession<S>,
    request: &PlayerCommandRequest,
    correlation_id: &str,
) -> Result<PlayerCommandResult, ApiError> {
    let fresh_before = session.fresh_command_decisions().len();
    let result = match submit_player_command_identity(identity, session, request, correlation_id) {
        Ok(result) => result,
        Err(error) => {
            let record = CommandActorRecord {
                command_id: request.command_id.clone(),
                user: identity.name.clone(),
                role: identity.role.as_str().to_owned(),
                authenticated: identity.authenticated,
                accepted: false,
                code: error.code.as_str().to_owned(),
                kind: request.kind.clone(),
                issued_at_tick: session.tick().get(),
            };
            record_actor(world_root, &record, correlation_id)?;
            return Err(error);
        }
    };
    let record = CommandActorRecord {
        command_id: result.command_id.clone(),
        user: identity.name.clone(),
        role: identity.role.as_str().to_owned(),
        authenticated: identity.authenticated,
        accepted: result.accepted,
        code: result.code.clone(),
        kind: result.kind.clone(),
        issued_at_tick: result.tick,
    };
    if let Err(error) = record_actor(world_root, &record, correlation_id) {
        // R68：审计写失败时不能留下一条“已裁决、未审计”的命令。撤回只对
        // 本会话这次新裁决的 id 生效；重复提交返回的是缓存裁决，跨进程注入的
        // 原裁决也不在 `fresh_decisions` 里，两类都不能在这里被误删。
        if session.fresh_command_decisions().len() > fresh_before
            && let Ok(command_id) = CommandId::new(result.command_id.as_str())
        {
            session.withdraw_command(&command_id);
        }
        return Err(error);
    }
    Ok(result)
}

fn record_actor(
    world_root: &Path,
    record: &CommandActorRecord,
    correlation_id: &str,
) -> Result<(), ApiError> {
    CommandActorLog::new(world_root)
        .append(std::slice::from_ref(record))
        .map_err(|error| {
            ApiError::internal(
                format!("the command actor audit could not be written: {error}"),
                correlation_id,
            )
        })
}

fn submit_player_command_identity<S: SaveSink>(
    identity: &Identity,
    session: &mut WorldSession<S>,
    request: &PlayerCommandRequest,
    correlation_id: &str,
) -> Result<PlayerCommandResult, ApiError> {
    if !identity.can_write() {
        return Err(crate::access::denied_identity(
            identity,
            "submit a player command",
            correlation_id,
        ));
    }
    let meta = session.world().meta.clone();
    let world_id = meta.world_id.to_hex();
    if request.world_id != world_id {
        return Err(invalid(
            format!(
                "world_id {} does not match the open world {world_id}",
                request.world_id
            ),
            correlation_id,
        ));
    }
    let command_id = CommandId::new(request.command_id.as_str())
        .map_err(|error| invalid(format!("command_id: {error}"), correlation_id))?;
    let revision = match request.expected_revision {
        Some(value) => Revision::new(value),
        None => meta.revision,
    };
    let (kind, payload) = payload_for(request, correlation_id)?;
    let envelope = CommandEnvelope::new(
        command_id,
        meta.world_id,
        revision,
        meta.tick,
        Source::User,
        KindId::new(kind.as_str())
            .map_err(|error| invalid(format!("kind: {error}"), correlation_id))?,
        Payload::new(payload),
    );
    let outcome = session.submit_command(envelope.clone()).map_err(|error| {
        ApiError::internal(
            format!("the command could not be submitted: {error}"),
            correlation_id,
        )
    })?;
    let (code, accepted, detail) = match &outcome {
        CommandOutcome::Accepted { .. } => {
            (world_sim::command::ACCEPTED.to_owned(), true, String::new())
        }
        CommandOutcome::Rejected { code, detail, .. } => {
            ((*code).to_owned(), false, detail.clone())
        }
    };
    Ok(PlayerCommandResult {
        command_id: request.command_id.clone(),
        kind,
        code,
        accepted,
        detail,
        tick: meta.tick.get(),
        revision: revision.get(),
        commands_applied: session.commands_applied(),
        commands_rejected: session.commands_rejected(),
    })
}

/// 把会话里尚未写进命令日志的信封追加到 `<world>/inputs/commands.wcin`。
///
/// R43 的输入日志只有 `worldctl` 在写，Studio/Tauri 的 `player_command` 只把命令交给
/// 会话内存；因此 Studio 下含命令的世界在新进程里仍不可重放（OPEN-48 的剩余项）。
/// 本函数补上这一半：调用方必须在**推进/保存之前**调用它。日志可能领先快照，
/// 打开世界时用 `CommandLog::load_committed(快照 tick)` 过滤；这样日志写失败时
/// 世界不推进，日志写成功而保存失败时领先的记录也不会被重新注入。
///
/// 去重按 `command_id`：`WorldSession` 对同一 id 的重复提交直接返回旧裁决，不会把它
/// 再放进 `command_history`；但日志可能由上一进程写过一部分，所以这里仍读旧日志建集合。
/// 被拒绝的命令也会被记录——它们会写 `command.rejected` 事件，属于世界事实。
///
/// # 错误
///
/// 旧日志损坏（坏魔数、截断记录）或新记录写不进去时返回 [`InputLogError`]。调用方
/// 不得推进世界：此时命令还没有落地，错误说明这次提交没有开始。
pub(crate) fn record_command_history<S: SaveSink>(
    world_root: &Path,
    session: &WorldSession<S>,
) -> Result<usize, InputLogError> {
    let history = session.command_history();
    if history.is_empty() {
        return Ok(0);
    }

    let log = CommandLog::new(world_root);
    let mut seen: BTreeSet<String> = log
        .load()?
        .into_iter()
        .map(|envelope| envelope.command_id().as_str().to_owned())
        .collect();
    let fresh: Vec<CommandEnvelope> = history
        .iter()
        .filter(|envelope| seen.insert(envelope.command_id().as_str().to_owned()))
        .cloned()
        .collect();
    let written = fresh.len();
    log.append(&fresh)?;
    Ok(written)
}

/// 把会话里尚未写进台账的裁决追加到 `<world>/inputs/commands.decisions`。
///
/// 与 [`record_command_history`] 一样，调用方必须在**推进/保存之前**调用它。
/// 命令日志与裁决台账是两份旁证：前者让回放重新裁决，后者让重启后的同一个
/// `command_id` 返回第一次的结果，而不是 `DUPLICATE_COMMAND`。
///
/// # 错误
///
/// 旧台账损坏或新记录写不进去时返回 [`DecisionLogError`]；调用方不得推进世界。
pub(crate) fn record_command_decisions<S: SaveSink>(
    world_root: &Path,
    session: &WorldSession<S>,
) -> Result<usize, DecisionLogError> {
    let fresh = session.fresh_command_decisions();
    let log = DecisionLog::new(world_root);
    log.append(fresh)?;
    Ok(fresh.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::Role;
    use crate::test_support::{TempDataDir, load_world, seed_world, seed_world_with};
    use world_domain::WorldId;
    use world_store::CommandActorLog;

    fn tax_request(world: WorldId, command_id: &str) -> PlayerCommandRequest {
        PlayerCommandRequest {
            world_id: world.to_hex(),
            command_id: command_id.to_owned(),
            expected_revision: None,
            kind: COMMAND_KIND_SET_MARKET_TAX.to_owned(),
            location: None,
            tax_bp: Some(800),
            being: None,
            amount: None,
            intent: None,
            field: None,
            value: None,
            region: None,
            censorship_bp: None,
            parcel: None,
            improved_bp: None,
            practice: None,
        }
    }

    #[test]
    fn an_observer_cannot_submit_a_command() {
        let dir = TempDataDir::new("observer-command");
        let world = WorldId::from_bytes([0x51; 16]);
        seed_world(dir.path(), world, "Observer", 0, 1);
        let mut session = load_world(dir.path(), world);
        session.start().expect("start");
        let request = tax_request(world, "observer-1");
        let error = submit_player_command_as(Role::Observer, &mut session, &request, "corr")
            .expect_err("observer must be refused");
        assert_eq!(error.code, crate::error::ErrorCode::PermissionDenied);
        assert!(error.message.contains("user local (observer)"), "{error}");
        assert!(session.command_history().is_empty());
    }

    #[test]
    fn audit_write_failure_withdraws_the_fresh_command() {
        let dir = TempDataDir::new("actor-audit-failure");
        let world = WorldId::from_bytes([0x53; 16]);
        let being_id = world_domain::EntityId::from_parts(world_domain::EntityKind::Being, 1)
            .expect("being id");
        let location_id = world_domain::EntityId::from_parts(world_domain::EntityKind::Location, 1)
            .expect("location id");
        seed_world_with(dir.path(), world, "Audit failure", 0, 1, |state| {
            state.society.beings.insert(
                being_id,
                world_sim::state::Being {
                    id: being_id,
                    name: "A".to_owned(),
                    location: location_id,
                    hunger: world_domain::BasisPoints::ZERO,
                    energy: world_domain::BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        });
        let mut session = load_world(dir.path(), world);
        session.start().expect("start");

        // 让审计追加失败：把本应是文件的路径做成目录。提交本身会成功裁决，
        // 只有 record_actor 会失败，正好覆盖 R68 的回滚路径。
        let inputs = dir.path().join("inputs");
        std::fs::create_dir_all(&inputs).expect("inputs");
        let actor_path = inputs.join(world_store::ACTOR_LOG_FILE);
        std::fs::create_dir(&actor_path).expect("make audit path a directory");

        let mut request = tax_request(world, "audit-failure");
        request.kind = world_domain::COMMAND_KIND_ORDER_BEING.to_owned();
        request.tax_bp = None;
        request.being = Some(being_id.to_base32());
        request.intent = Some("idle".to_owned());
        let operator = Identity::legacy_named("alice", Role::Operator);
        let error = submit_player_command_authenticated(
            dir.path(),
            &operator,
            &mut session,
            &request,
            "corr",
        )
        .expect_err("audit write must fail");
        assert_eq!(error.code, crate::error::ErrorCode::Internal);
        assert!(
            session.command_history().is_empty(),
            "{}",
            "审计失败后不能留下输入历史"
        );
        assert_eq!(session.commands_applied(), 0);
        assert_eq!(session.commands_rejected(), 0);

        // 修好审计路径后同 id 可以重新裁决，证明队列、历史与幂等缓存都被撤回。
        std::fs::remove_dir(&actor_path).expect("remove broken audit path");
        let result = submit_player_command_authenticated(
            dir.path(),
            &operator,
            &mut session,
            &request,
            "corr",
        )
        .expect("retry after audit repair");
        assert!(result.accepted);
        assert_eq!(session.commands_applied(), 1);
        assert_eq!(session.command_history().len(), 1);
    }

    #[test]
    fn duplicate_audit_failure_keeps_the_original_fresh_command() {
        let dir = TempDataDir::new("actor-audit-duplicate");
        let world = WorldId::from_bytes([0x54; 16]);
        let being_id = world_domain::EntityId::from_parts(world_domain::EntityKind::Being, 1)
            .expect("being id");
        let location_id = world_domain::EntityId::from_parts(world_domain::EntityKind::Location, 1)
            .expect("location id");
        seed_world_with(dir.path(), world, "Audit duplicate", 0, 1, |state| {
            state.society.beings.insert(
                being_id,
                world_sim::state::Being {
                    id: being_id,
                    name: "A".to_owned(),
                    location: location_id,
                    hunger: world_domain::BasisPoints::ZERO,
                    energy: world_domain::BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        });
        let mut session = load_world(dir.path(), world);
        session.start().expect("start");
        let operator = Identity::legacy_named("alice", Role::Operator);
        let mut request = tax_request(world, "audit-duplicate");
        request.kind = world_domain::COMMAND_KIND_ORDER_BEING.to_owned();
        request.tax_bp = None;
        request.being = Some(being_id.to_base32());
        request.intent = Some("idle".to_owned());

        let first = submit_player_command_authenticated(
            dir.path(),
            &operator,
            &mut session,
            &request,
            "corr",
        )
        .expect("first submission");
        assert!(first.accepted);
        assert_eq!(session.commands_applied(), 1);
        assert_eq!(session.fresh_command_decisions().len(), 1);

        // 第一次审计已经成功；把文件换成目录，让同一 id 的重复提交在写审计时失败。
        let actor_path = dir.path().join("inputs").join(world_store::ACTOR_LOG_FILE);
        std::fs::remove_file(&actor_path).expect("remove audit file");
        std::fs::create_dir(&actor_path).expect("make audit path a directory");
        let error = submit_player_command_authenticated(
            dir.path(),
            &operator,
            &mut session,
            &request,
            "corr",
        )
        .expect_err("duplicate audit write must fail");
        assert_eq!(error.code, crate::error::ErrorCode::Internal);
        // 重复提交没有产生新的 fresh decision；审计失败不能把原来那条已接受、
        // 仍在队列里的命令一起撤回。
        assert_eq!(session.commands_applied(), 1);
        assert_eq!(session.fresh_command_decisions().len(), 1);
        assert_eq!(session.command_history().len(), 1);
    }

    #[test]
    fn authenticated_submission_writes_one_actor_record_per_attempt() {
        let dir = TempDataDir::new("actor-audit");
        let world = WorldId::from_bytes([0x52; 16]);
        seed_world(dir.path(), world, "Audit", 0, 1);
        let mut session = load_world(dir.path(), world);
        session.start().expect("start");

        let operator = Identity::legacy_named("alice", Role::Operator);
        let mut request = tax_request(world, "actor-accepted");
        request.kind = COMMAND_KIND_SET_CIVIL_LAW.to_owned();
        request.location = None;
        request.tax_bp = None;
        request.field = Some("adult_from_years".to_owned());
        request.value = Some(18);
        let result = submit_player_command_authenticated(
            dir.path(),
            &operator,
            &mut session,
            &request,
            "corr",
        )
        .expect("operator");
        assert_eq!(result.command_id, "actor-accepted");

        let observer = Identity::legacy_named("bob", Role::Observer);
        let rejected = tax_request(world, "actor-rejected");
        let error = submit_player_command_authenticated(
            dir.path(),
            &observer,
            &mut session,
            &rejected,
            "corr",
        )
        .expect_err("observer");
        assert_eq!(error.code, crate::error::ErrorCode::PermissionDenied);

        let records = CommandActorLog::new(dir.path()).load().expect("audit");
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].user, "alice");
        assert_eq!(records[0].accepted, result.accepted);
        assert_eq!(records[0].code, result.code);
        assert_eq!(records[1].user, "bob");
        assert!(!records[1].accepted);
        assert_eq!(records[1].code, "PERMISSION_DENIED");
    }

    #[test]
    fn an_improve_parcel_request_encodes_the_frozen_payload() {
        let world = WorldId::from_bytes([0x54; 16]);
        let parcel = EntityId::from_parts(world_domain::EntityKind::Parcel, 7).expect("parcel");
        let mut request = tax_request(world, "improve-1");
        request.kind = COMMAND_KIND_IMPROVE_PARCEL.to_owned();
        request.tax_bp = None;
        request.parcel = Some(parcel.to_base32());
        request.improved_bp = Some(7_500);
        let (kind, payload) = payload_for(&request, "corr").expect("payload");
        assert_eq!(kind, COMMAND_KIND_IMPROVE_PARCEL);
        let decoded = ImproveParcelPayload::from_bytes(&payload).expect("decodes");
        assert_eq!(decoded.parcel(), parcel);
        assert_eq!(decoded.improved_bp(), 7_500);

        request.improved_bp = Some(MAX_IMPROVED_BP + 1);
        let error = payload_for(&request, "corr").expect_err("over the cap");
        assert!(error.message.contains("at most 10000"), "{}", error.message);
    }

    #[test]
    fn a_set_parcel_practice_request_encodes_the_named_practice() {
        let world = WorldId::from_bytes([0x55; 16]);
        let parcel = EntityId::from_parts(world_domain::EntityKind::Parcel, 8).expect("parcel");
        let mut request = tax_request(world, "practice-1");
        request.kind = COMMAND_KIND_SET_PARCEL_PRACTICE.to_owned();
        request.tax_bp = None;
        request.parcel = Some(parcel.to_base32());
        request.practice = Some("contour".to_owned());
        let (kind, payload) = payload_for(&request, "corr").expect("payload");
        assert_eq!(kind, COMMAND_KIND_SET_PARCEL_PRACTICE);
        let decoded = SetParcelPracticePayload::from_bytes(&payload).expect("decodes");
        assert_eq!(decoded.parcel(), parcel);
        assert_eq!(decoded.practice(), ParcelPractice::CONTOUR.code());

        request.practice = None;
        let error = payload_for(&request, "corr").expect_err("missing practice");
        assert!(
            error.message.contains("practice is required"),
            "{}",
            error.message
        );
        request.practice = Some("terrace".to_owned());
        let error = payload_for(&request, "corr").expect_err("unknown practice");
        assert!(
            error.message.contains("generic or contour"),
            "{}",
            error.message
        );
    }
}
