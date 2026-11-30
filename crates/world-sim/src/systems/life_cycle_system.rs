//! `life`（id 22）：教育、创伤、疾病、医疗护理与死亡级联。
//!
//! # 这个 system 是什么，不是什么
//!
//! 这是 [`crate::life`] 的外壳。模块拥有记录模型和规则；
//! 这个 system 决定在某个 tick *哪些*记录被写入，并把它们写成事实。
//!
//! 它不给 being 年龄、血条或 mood。[`crate::state::Being`] 没有
//! 那些，加上它们会改变每份快照的 postcard 布局 —— 那是一次 schema 变更，
//! 由 [`world_domain::SchemaVersion`] 的所有者负责。因此本次移植把整项
//! 能力留在事实日志里：教育是阶梯上的一级，创伤是一段
//! 有起止的区间，疾病是有严重度的发病，一次就诊是链条上的一个环 —— 那个
//! chain. What CAP-053 asks for — "生命周期单调、医疗记录可追溯" — is exactly what a log can
//! 承诺：阶梯永不下降，每次就诊都指向前一次就诊。
//!
//! 这个选择的代价被明说：创伤不会让人变慢，治愈的疾病也不会
//! 恢复任何人的能量，因为没有能量可以*作为健康*恢复。
//! 想要效果的消费者可以从事实派生它；本切片做不到，也不
//! 假装做得到。
//!
//! # 一个 tick 内的办事顺序
//!
//! 1. **死亡** —— 对本次 tick 的每条 `being.died` 事实，写一条 `life.cascade`
//!    点名哀悼者，然后为这些哀悼者掷一次丧亲创伤。
//! 2. **康复** —— 关闭区间已尽的创伤，以及最短病程已过、
//!    且其 being 不再情绪低落的疾病。
//! 3. **教育** —— 每个当地年一个学年窗口；尚未在本次窗口就学的 being
//!    为一级掷骰。
//! 4. **疾病** —— 情绪低落且没有未愈疾病的 being 为其掷骰。
//! 5. **医疗护理** —— 有未愈疾病且近期未就医的 being
//!    按当地设施的失败率掷骰。
//!
//! 康复排在疾病之前，所以本 tick 关闭的创伤不会在同一 tick 既关闭又把
//! 其携带者推入情绪低落；死亡排在最前，使级联能在失去某人的那一刻
//! 点名哀悼者。
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 `HashMap`。being 按 [`std::collections::BTreeMap`] 顺序访问，
//! 死亡按主语 id 排序，每个进入 payload 的集合都先排序。
//! 唯一的随机性是 system 自己的 [`world_rng`] 流：每个 being（或每个
//! 地点）每个用途一条流，按固定顺序抽取，所以同一份日志产出同一批 event。
//! 每个循环都有上限，所以拥挤的世界与空世界代价相同。

use world_domain::{
    Cadence, EntityId, EventActor, EventSequence, Grams, KindId, Payload, SchemaVersion, Stage,
    StateLens, SystemId, SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::life::{
    self, Illness, IllnessKind, MedicalVisit, Recovery, RecoveryFamily, Trauma, TraumaKind,
    VisitOutcome,
};
use crate::system::{System, SystemContext};

/// life-cycle system 的注册表 id。
pub const SYSTEM_ID: SystemId = SystemId::new(22);

/// 审视生命周期的频率：每 tick，使一次死亡在发生当 tick 即级联。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持一致。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Physical,
        StateLens::Narrative,
    ],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 一整条基点刻度，用于与 `*_BP` 概率比较的掷骰。
const BP_SCALE: u32 = 10_000;

/// 有多少种不同的疾病；在 `0..3` 中抽取一个即选定。
const ILLNESS_KIND_COUNT: u32 = 3;

/// life-cycle 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct LifeCycleSystem;

impl LifeCycleSystem {
    /// 一个新的 life-cycle system。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for LifeCycleSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let cascade_kind = resolve(life::cascade_kind())?;
        let trauma_kind = resolve(life::trauma_kind())?;
        let trauma_recovered_kind = resolve(life::trauma_recovered_kind())?;
        let illness_kind = resolve(life::illness_kind())?;
        let illness_healed_kind = resolve(life::illness_healed_kind())?;
        let education_kind = resolve(life::education_kind())?;
        let medical_kind = resolve(life::medical_kind())?;

        let day = life::day_of(cx.state, now);
        let window = life::school_window_of(cx.state, now);
        let ledger = life::ledger(cx.state, now);
        // 本模块中的概率按当地年计，所以掷这些概率的分支
        // 每个当地日运行一次 —— 在当天的第一个 tick —— 而不是每 tick 一次。
        // 每 tick 掷一次会在世界的头一个小时里把每年三成的机会变成必然。
        // 下面的级联分支是例外：它从变更窗口读*本* tick 的死亡，
        // 所以必须每 tick 运行。
        let day_start = crate::tick::is_first_tick_of_day(cx.state, now);

        // 1. 死者被哀悼，哀悼留下痕迹。
        write_cascades(cx, &ledger, day, &cascade_kind, &trauma_kind, out)?;

        if !day_start {
            return Ok(());
        }

        // 2. 时间已尽的记录被关闭。
        write_recoveries(
            cx,
            &ledger,
            day,
            &trauma_recovered_kind,
            &illness_healed_kind,
            out,
        )?;

        // 3. 就学，每个 being 每个当地年一个窗口。
        write_education(cx, &ledger, window, &education_kind, out)?;

        // 4. 疾病跟随情绪低落而来。
        write_illnesses(cx, &ledger, day, &illness_kind, out)?;

        // 5. 医师接诊所有仍未痊愈者。
        write_visits(cx, &ledger, day, &medical_kind, out)?;

        Ok(())
    }
}

/// 解析一个事实 kind，把命名失败转成 system 错误。
fn resolve(source: Result<KindId, world_domain::DomainError>) -> Result<KindId, SystemError> {
    source.map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

/// 从 `stream` 掷出一个基点值。
///
/// 调用方保留该流：同键的两条流是同一条流，所以从一个地方抽两次
/// 必须从一条流里抽两次。
fn draw(stream: &mut world_rng::RngStream) -> Result<u32, SystemError> {
    stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })
}

/// 推入一条关于 `subject`、携带 `payload` 的事实。
fn push(out: &mut ChangeSet, kind: &KindId, subject: EntityId, payload: Vec<u8>) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(payload)),
    });
}

/// 对本次 tick 的每个死亡写一条级联，再写它引发的丧亲创伤。
fn write_cascades(
    cx: &SystemContext<'_>,
    ledger: &life::LifeLedger,
    day: u32,
    cascade_kind: &KindId,
    trauma_kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut deaths = life::deaths_this_tick(cx.events);
    deaths.sort_by_key(|event| event.subject().raw());

    let mut cascades = 0usize;
    let mut traumas = 0usize;
    for death in deaths {
        if cascades >= life::MAX_CASCADE_PER_TICK {
            break;
        }
        let deceased = death.subject();
        if ledger.has_cascade(deceased) {
            continue;
        }
        let cascade = life::cascade_for(cx.state, deceased);
        let mourners = cascade.mourners.clone();
        push(out, cascade_kind, deceased, cascade.to_payload());
        cascades += 1;

        for mourner in mourners {
            if traumas >= life::MAX_TRAUMA_PER_TICK {
                break;
            }
            if !matches!(cx.state.society.beings.get(&mourner), Some(record) if record.alive) {
                continue;
            }
            // 同时只保留一段未愈创伤：第二次丧亲不得在尚未结束第一次哀悼的
            // being 身上叠加第二段区间。
            if !ledger.open_traumas(mourner, day).is_empty() {
                continue;
            }
            let mut stream = cx.rng.stream(mourner, Purpose::Narrative);
            let chance = draw(&mut stream)?;
            if !life::triggers(i64::from(chance), life::DEATH_TRAUMA_BP) {
                continue;
            }
            let duration = draw(&mut stream)?;
            let trauma = Trauma {
                being: mourner,
                kind: TraumaKind::Grief,
                start_day: day,
                end_day: day.saturating_add(life::roll_trauma_days(duration)),
            };
            push(out, trauma_kind, mourner, trauma.to_payload());
            traumas += 1;
        }
    }
    Ok(())
}

/// 关闭时间已尽的创伤和疾病。
fn write_recoveries(
    cx: &SystemContext<'_>,
    ledger: &life::LifeLedger,
    day: u32,
    trauma_kind: &KindId,
    illness_kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut closed = 0usize;
    let beings: Vec<EntityId> = cx
        .state
        .society
        .beings
        .values()
        .map(|record| record.id)
        .collect();

    // 先处理创伤：区间已尽的创伤无掷骰关闭，因为时长
    // 在创伤开启时已经抽过。
    for being in &beings {
        if closed >= life::MAX_RECOVERY_PER_TICK {
            break;
        }
        let mut seen: Vec<u8> = Vec::new();
        for trauma in ledger.open_traumas(*being, day) {
            if closed >= life::MAX_RECOVERY_PER_TICK {
                break;
            }
            if day < trauma.end_day {
                continue;
            }
            let code = trauma.kind.code();
            if seen.contains(&code) {
                continue;
            }
            seen.push(code);
            let recovery = Recovery {
                being: *being,
                family: RecoveryFamily::Trauma,
                kind: code,
                day,
            };
            push(out, trauma_kind, *being, recovery.to_payload());
            closed += 1;
        }
    }

    // 疾病只有在最短病程已过*且*该 being 不再情绪低落时才关闭，
    // 并且还要掷骰 —— 长期疾病不是死刑，但也
    // 不是走过场。
    let mut healed = 0usize;
    for being in &beings {
        if healed >= life::MAX_RECOVERY_PER_TICK {
            break;
        }
        let Some(record) = cx.state.society.beings.get(being) else {
            continue;
        };
        if !record.alive {
            continue;
        }
        let open = ledger.open_illnesses(*being, day);
        if open.is_empty() {
            continue;
        }
        let open_traumas = ledger.open_traumas(*being, day).len();
        if life::in_low_mood(record.energy, open_traumas) {
            continue;
        }
        let available: Vec<&Illness> = open
            .iter()
            .filter(|illness| {
                day.saturating_sub(illness.onset_day) >= life::ILLNESS_MIN_DURATION_DAYS
            })
            .collect();
        if available.is_empty() {
            continue;
        }
        let mut stream = cx.rng.stream(*being, Purpose::Event);
        let chance = draw(&mut stream)?;
        if !life::triggers(i64::from(chance), life::ILLNESS_SELF_HEAL_BP) {
            continue;
        }
        let mut seen: Vec<u8> = Vec::new();
        for illness in available {
            if healed >= life::MAX_RECOVERY_PER_TICK {
                break;
            }
            let code = illness.kind.code();
            if seen.contains(&code) {
                continue;
            }
            seen.push(code);
            let recovery = Recovery {
                being: *being,
                family: RecoveryFamily::Illness,
                kind: code,
                day,
            };
            push(out, illness_kind, *being, recovery.to_payload());
            healed += 1;
        }
    }
    Ok(())
}

/// 让本次窗口尚未就学的 being 为一级掷骰。
fn write_education(
    cx: &SystemContext<'_>,
    ledger: &life::LifeLedger,
    window: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    for record in cx.state.society.beings.values() {
        if written >= life::MAX_EDUCATION_PER_TICK {
            break;
        }
        if !life::education_eligible(record, life::EDUCATION_MIN_ENERGY_BP) {
            continue;
        }
        if ledger.attended_in(record.id, window) {
            continue;
        }
        let current = ledger.ladder(record.id);
        if current >= life::EDUCATION_LADDER_MAX {
            continue;
        }
        let mut stream = cx.rng.stream(record.id, Purpose::BeingTraits);
        let chance = draw(&mut stream)?;
        if !life::triggers(i64::from(chance), life::EDUCATION_PROBABILITY_BP) {
            continue;
        }
        let dropout = draw(&mut stream)?;
        let rung = draw(&mut stream)?;
        let subject_draw = draw(&mut stream)?;

        // 辍学者仍消耗该窗口 —— 这正使它成为一次失败而非
        // 一次延后 —— 但它记录的是 being 已有的那一级。记录零
        // 会让阶梯下降，而那是 CAP-053 唯一禁止的事。
        let dropped_out = life::triggers(i64::from(dropout), life::EDUCATION_DROP_OUT_BP);
        let ladder = if dropped_out {
            current
        } else {
            life::promote_ladder(current, rung)
        };
        let payload = life::EducationRecord {
            being: record.id,
            window,
            ladder,
            promoted: !dropped_out && ladder > current,
            subject: life::subject_of(subject_draw),
        };
        push(out, kind, record.id, payload.to_payload());
        written += 1;
    }
    Ok(())
}

/// 让情绪低落且尚未患病的 being 得一场病。
fn write_illnesses(
    cx: &SystemContext<'_>,
    ledger: &life::LifeLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    for record in cx.state.society.beings.values() {
        if written >= life::MAX_ILLNESS_PER_TICK {
            break;
        }
        if !record.alive {
            continue;
        }
        if !ledger.open_illnesses(record.id, day).is_empty() {
            continue;
        }
        let open_traumas = ledger.open_traumas(record.id, day).len();
        if !life::in_low_mood(record.energy, open_traumas) {
            continue;
        }
        let mut stream = cx.rng.stream(record.id, Purpose::BeingCognition);
        let chance = draw(&mut stream)?;
        if !life::triggers(i64::from(chance), life::ILLNESS_PROBABILITY_BP) {
            continue;
        }
        let kind_draw = stream
            .next_u32_below(ILLNESS_KIND_COUNT)
            .map_err(|source| SystemError::Rng {
                system: SYSTEM_ID,
                source,
            })?;
        let severity_draw = draw(&mut stream)?;
        let Some(illness_kind) = IllnessKind::from_code(u8::try_from(kind_draw).unwrap_or(0))
        else {
            continue;
        };
        let illness = Illness {
            being: record.id,
            kind: illness_kind,
            severity: life::roll_illness_severity(severity_draw),
            onset_day: day,
        };
        push(out, kind, record.id, illness.to_payload());
        written += 1;
    }
    Ok(())
}

/// 把仍未痊愈的 being 送去医师。
fn write_visits(
    cx: &SystemContext<'_>,
    ledger: &life::LifeLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    for record in cx.state.society.beings.values() {
        if written >= life::MAX_MEDICAL_PER_TICK {
            break;
        }
        if !record.alive {
            continue;
        }
        let open = ledger.open_illnesses(record.id, day);
        let Some(illness) = open.first().copied() else {
            continue;
        };
        if ledger
            .last_visit(record.id)
            .is_some_and(|last| day.saturating_sub(last.day) < life::MEDICAL_COOLDOWN_DAYS)
        {
            continue;
        }
        let capacity = cx
            .state
            .physical
            .locations
            .get(&record.location)
            .map_or(Grams::new(0), |location| location.food_capacity);
        let level = life::medical_level(capacity);
        let fail_bp = life::medical_fail_bp(level);
        let mut stream = cx.rng.stream(record.id, Purpose::Fate);
        let chance = draw(&mut stream)?;
        let outcome = if life::triggers(i64::from(chance), fail_bp) {
            VisitOutcome::Failed
        } else {
            VisitOutcome::Cured
        };
        let visit = MedicalVisit {
            // 标识符由当地日和病人作种子。上面的冷却时间禁止
            // 同一病人同一天两次就诊，所以该对是唯一的，system 无需
            // 知道 applier 将发放的序号。
            visit_id: life::visit_id_for(EventSequence::new(day), record.id),
            patient: record.id,
            level,
            outcome,
            severity: illness.severity,
            day,
            prev_visit: ledger.last_visit(record.id).map_or(0, |last| last.visit_id),
        };
        push(out, kind, record.id, visit.to_payload());
        written += 1;
    }
    Ok(())
}
