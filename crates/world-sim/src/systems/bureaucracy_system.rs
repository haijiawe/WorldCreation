//! `bureaucracy`（id 28）：官职、科举、年度考核、贪墨与党争。
//! (CAP-065).
//!
//! # 本系统是什么，以及不是什么
//!
//! 这是 [`crate::politics::bureaucracy`] 的外壳。该模块拥有记录模型、
//! 九个品级与概率曲线；本系统决定在某一天写下*哪条*记录。
//! tick.
//!
//! 它不给 being 一个品级字段，也不给定居点一座官衙。[`crate::state::Being`] 只带
//! 饥饿、精力、地点与生命标志，因此移植版从状态所携带的内容导出输入：
//! vigour 代替学识（[`bureaucracy::candidate_is_scholar`]），而
//! 世界的国库就是朝廷的钱袋（[`crate::state::Polity::treasury`]）。
//!
//! # 能力所依据的两个性质
//!
//! **任免可追溯** — who holds which grade today is
//! [`bureaucracy::BureaucracyLedger::office_of`]，对任命与免职事实的折账。
//! 不回写任何东西，因此回放会安置出同一个朝廷。
//!
//! **贪腐有账** — every embezzlement is its own fact carrying the amount and whether it was
//! 被发现，钱在同一变更集中离开世界国库。折账
//! 能复现年度总额（[`bureaucracy::BureaucracyLedger::embezzled_in`]）。
//!
//! # 一个 tick 内的办事顺序
//!
//! 1. **免职** —— 死亡或被囚的官员先失去官职，这样后续步骤
//!    看到的计数才是实际在任的朝廷。
//! 2. **科举** —— 在科举年，最多 [`bureaucracy::MAX_EXAMS_PER_TICK`] 名
//!    最优候选被考试并授职。
//! 3. **考核** —— 每年一次，朝廷的头尾各移动一个品级。
//! 4. **贪墨** —— 至多 [`bureaucracy::MAX_CORRUPTION_PER_TICK`]，每次抽干
//!    国库；每年至多一次全朝廷性贪墨，与旧引擎一致。
//! 5. **党争** —— 至多 [`bureaucracy::MAX_FACTIONALISM_PER_TICK`]，每个派系一次，
//!    year.
//!
//! # 确定性
//!
//! 没有时钟、没有浮点、没有 `HashMap`。being 与派系按标识符升序访问，
//! 每个循环都有上限，唯一的随机性来自本系统自己的 [`world_rng`] 流，按
//! being 或派系分键。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Money, Payload, SchemaVersion, Stage, StateLens,
    SystemId, SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::politics::bureaucracy::{
    self, Appointment, BureaucracyLedger, Corruption, Factionalism, Removal, RemovalCause, Review,
};
use crate::politics::{EXAM_ENTRY_GRADE, OfficePath};
use crate::system::{System, SystemContext};

/// bureaucracy 系统的注册 id。
pub const SYSTEM_ID: SystemId = SystemId::new(28);

/// 朝廷被审视的频率：每个 tick，因此死亡当天就能被看到，而
/// 年度步骤可通过日门禁抵达。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 已声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持同步。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Physical,
        StateLens::Polity,
        StateLens::Narrative,
    ],
    // JOB-0108：写的不再只有史册——赃款落进贪官的钱包（Economy），国库里那一头要减
    // （Polity）。这两个镜头以前没声明，因为那时「偷」只是从国库扣掉一个数。
    &[StateLens::Narrative, StateLens::Economy, StateLens::Polity],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 一个完整的基点刻度，用于与 `*_BP` 概率比较的掷骰。
const BP_SCALE: u32 = 10_000;

/// bureaucracy 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct BureaucracySystem;

impl BureaucracySystem {
    /// 一个新的 bureaucracy 系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for BureaucracySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        let day = crate::culture::day_of(cx.state, now);
        let year = crate::culture::year_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 {
            // 没有日历，这里的一切都无法按年引用，因此这里的一切都不成立。
            return Ok(());
        }

        // 本模块每条规则都按本地年或按科举周期引用，因此
        // 整个系统在本地日的第一 tick 工作，其他 tick 不动。
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let mut ledger = bureaucracy::ledger(cx.state, now);
        let year_start_day = day.saturating_sub(crate::culture::day_of_year(cx.state, now));

        // 1. 官职不能比其持有者活得更久，囚犯也会腾出席位。
        let vacancies = write_removals(cx, &ledger, day, &kinds, out);
        for being in &vacancies {
            ledger.offices.remove(being);
        }

        // 2. 科举：在科举年，最优候选被授职。
        let seated = if bureaucracy::is_exam_year(year) {
            write_examinations(cx, &ledger, day, year_start_day, days_per_year, &kinds, out)?
        } else {
            Vec::new()
        };
        for (being, grade) in &seated {
            let appointment = Appointment {
                being: *being,
                grade: *grade,
                path: OfficePath::Court,
                day,
            };
            push(out, &kinds.appointment, *being, appointment.to_payload());
            ledger.offices.insert(*being, appointment);
        }

        // 3. 年度考核让朝廷的头尾各移动一个品级。
        if day == year_start_day {
            write_reviews(cx, &ledger, day, year_start_day, days_per_year, &kinds, out)?;
        }

        // 4. 贪墨：钱袋属于世界，因此钱在同一变更集中离开它。
        let embezzled =
            write_corruption(cx, &ledger, day, year_start_day, days_per_year, &kinds, out)?;

        // 5. 足够大的派系内部的党争。
        write_factionalism(cx, &ledger, day, year_start_day, days_per_year, &kinds, out)?;

        // 6. 本 tick 每移走一枚钱币，就写一次国库。同一变更集中两次写入
        //    会让账本取决于应用顺序而非事实。
        if embezzled > 0 {
            out.push(Mutation::AddPolityTreasury {
                delta: Money::new(-embezzled),
            });
        }

        Ok(())
    }
}

/// 本系统写入的事实 kind，一次性解析。
fn kinds() -> Result<BureaucracyKinds, SystemError> {
    Ok(BureaucracyKinds {
        appointment: resolve(bureaucracy::appointment_kind())?,
        removal: resolve(bureaucracy::removal_kind())?,
        exam: resolve(bureaucracy::exam_kind())?,
        review: resolve(bureaucracy::review_kind())?,
        corruption: resolve(bureaucracy::corruption_kind())?,
        factionalism: resolve(bureaucracy::factionalism_kind())?,
    })
}

/// 已解析的事实 kind。
struct BureaucracyKinds {
    /// 一个 being 就任官职。
    appointment: KindId,
    /// 一个 being 失去官职。
    removal: KindId,
    /// 举行了一场科举。
    exam: KindId,
    /// 一名官员接受了考核。
    review: KindId,
    /// 一名官员贪墨。
    corruption: KindId,
    /// 一个派系遭遇党争。
    factionalism: KindId,
}

/// 解析一个事实 kind，把命名失败转成系统错误。
fn resolve(source: Result<KindId, world_domain::DomainError>) -> Result<KindId, SystemError> {
    source.map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

/// 推送一条关于 `subject`、携带 `payload` 的事实。
fn push(out: &mut ChangeSet, kind: &KindId, subject: EntityId, payload: Vec<u8>) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(payload)),
    });
}

/// 从 `stream` 抽取一次基点掷骰，以规则所取的 `i32` 形式。
fn draw(stream: &mut world_rng::RngStream) -> Result<i32, SystemError> {
    let roll = stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    Ok(i32::try_from(roll).unwrap_or(i32::MAX))
}

/// 腾出所有持有者已死亡或被囚的官职，并报告腾出的席位。
fn write_removals(
    cx: &SystemContext<'_>,
    ledger: &BureaucracyLedger,
    day: u32,
    kinds: &BureaucracyKinds,
    out: &mut ChangeSet,
) -> Vec<EntityId> {
    let mut written = Vec::new();
    if bureaucracy::MAX_REMOVALS_PER_TICK == 0 {
        return written;
    }
    for being in ledger.officials() {
        if written.len() >= bureaucracy::MAX_REMOVALS_PER_TICK {
            break;
        }
        let cause = match cx.state.society.beings.get(&being) {
            None => Some(RemovalCause::Died),
            Some(entry) if !entry.alive => Some(RemovalCause::Died),
            Some(_) if crate::law::is_imprisoned(cx.state, cx.tick, being) => {
                Some(RemovalCause::Convicted)
            }
            Some(_) => None,
        };
        let Some(cause) = cause else {
            continue;
        };
        let removal = Removal { being, cause, day };
        push(out, &kinds.removal, being, removal.to_payload());
        written.push(being);
    }
    written
}

/// 举行科举：按配额授职最优候选，并报告被占的席位。
fn write_examinations(
    cx: &SystemContext<'_>,
    ledger: &BureaucracyLedger,
    day: u32,
    year_start_day: u32,
    days_per_year: u32,
    kinds: &BureaucracyKinds,
    out: &mut ChangeSet,
) -> Result<Vec<(EntityId, u8)>, SystemError> {
    if bureaucracy::MAX_EXAMS_PER_TICK == 0 {
        return Ok(Vec::new());
    }
    let mut candidates: Vec<(u16, EntityId)> = cx
        .state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .filter(|being| !ledger.is_official(being.id))
        .filter(|being| bureaucracy::candidate_is_scholar(cx.state, being.id))
        .filter(|being| !ledger.examined_this_year(being.id, year_start_day, days_per_year))
        .filter_map(|being| {
            bureaucracy::exam_score(cx.state, being.id).map(|score| (score, being.id))
        })
        .collect();
    // 分数最高者优先，同分时按较低标识符，因此考试不能依赖
    // 迭代顺序。
    candidates
        .sort_unstable_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));

    let seats = bureaucracy::seats_for(candidates.len());
    let mut seated: Vec<(EntityId, u8)> = Vec::new();
    for (score, being) in candidates {
        if seated.len() >= bureaucracy::MAX_EXAMS_PER_TICK || seated.len() >= seats {
            break;
        }
        let exam = bureaucracy::Exam {
            being,
            grade: EXAM_ENTRY_GRADE,
            score,
            day,
        };
        push(out, &kinds.exam, being, exam.to_payload());
        seated.push((being, EXAM_ENTRY_GRADE));
    }
    Ok(seated)
}

/// 每年考核朝廷一次：头部的升一个品级，尾部的降一个品级，中部
/// 留在原处，但仍被记录为已考核。
fn write_reviews(
    cx: &SystemContext<'_>,
    ledger: &BureaucracyLedger,
    day: u32,
    year_start_day: u32,
    days_per_year: u32,
    kinds: &BureaucracyKinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if bureaucracy::MAX_REVIEWS_PER_TICK == 0 {
        return Ok(());
    }
    let mut ranked: Vec<(u16, u8, EntityId)> = ledger
        .officials()
        .into_iter()
        .filter(|being| !ledger.reviewed_this_year(*being, year_start_day, days_per_year))
        .filter_map(|being| {
            let grade = ledger.grade_of(being)?;
            bureaucracy::exam_score(cx.state, being).map(|score| (score, grade, being))
        })
        .collect();
    ranked.sort_unstable_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| left.1.cmp(&right.1))
            .then_with(|| left.2.cmp(&right.2))
    });

    let officials = ranked.len();
    let promotions = bureaucracy::promotions_for(officials);
    let demotions = bureaucracy::demotions_for(officials);
    let demotion_start = officials.saturating_sub(demotions);
    for (index, (_score, grade, being)) in ranked
        .into_iter()
        .enumerate()
        .take(bureaucracy::MAX_REVIEWS_PER_TICK)
    {
        let after = if index < promotions {
            bureaucracy::promote(grade).unwrap_or(grade)
        } else if index >= demotion_start {
            bureaucracy::demote(grade).unwrap_or(grade)
        } else {
            grade
        };
        let review = Review {
            being,
            before: grade,
            after,
            day,
        };
        push(out, &kinds.review, being, review.to_payload());
    }
    Ok(())
}

/// 让一名官员贪墨，并报告有多少钱离开国库。
///
/// JOB-0108：未查获的赃款进贪官自己的钱包（见 `write_corruption` 尾部的说明），查获的留在
/// 国库里。返回值只算「真的离开国库」的那部分，调用处据此写一次国库变动。
///
/// 旧引擎允许每朝廷每年一次贪墨，因此该规则从折账读出 ——
/// 「本地方年是否发生过贪墨」—— 而不是记在字段里。
fn write_corruption(
    cx: &SystemContext<'_>,
    ledger: &BureaucracyLedger,
    day: u32,
    year_start_day: u32,
    days_per_year: u32,
    kinds: &BureaucracyKinds,
    out: &mut ChangeSet,
) -> Result<i64, SystemError> {
    let rules = &cx.state.rules;
    // 规则里存 u32，循环里数的是 usize：换算一次，越界当「不限」。
    let max_per_tick = usize::try_from(rules.max_corruption_per_tick).unwrap_or(usize::MAX);
    if max_per_tick == 0 {
        return Ok(0);
    }
    if ledger.embezzled_in(year_start_day, days_per_year) > 0 {
        return Ok(0);
    }
    // 能偷的只有国库里真的有的钱。国库空着时这笔钱从未存在过，记成负数等于凭空**销毁**
    // 货币（JOB-0080 的守恒断言在默认注册表上抓到的就是这一条：tick 1 国库 0 → −42）。
    let mut budget = cx.state.polity.treasury.get().max(0);
    let mut total: i64 = 0;
    let mut written = 0usize;
    for being in ledger.officials() {
        if written >= max_per_tick {
            break;
        }
        let mut stream = cx.rng.stream(being, Purpose::Event);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > i64::from(rules.corruption_probability_bp.get()) {
            continue;
        }
        if budget <= 0 {
            break;
        }
        let amount_roll = draw(&mut stream)?;
        let span = rules
            .corruption_max_amount
            .saturating_sub(rules.corruption_min_amount);
        let offset = i64::from(amount_roll).rem_euclid(span + 1);
        let amount = (rules.corruption_min_amount + offset).min(budget);
        budget -= amount;
        let caught_roll = draw(&mut stream)?;
        let caught = i64::from(caught_roll) <= i64::from(rules.corruption_caught_bp.get());
        let fact = Corruption {
            being,
            amount,
            caught,
            day,
        };
        push(out, &kinds.corruption, being, fact.to_payload());
        // JOB-0108：偷到手又没被抓住的钱要落进贪官自己的钱包，不能从国库扣掉就没了。
        // 抓到的那些当作没偷成——钱留在国库里，所以只有未查获的部分才从国库减。
        if !caught {
            total = total.saturating_add(amount);
            let current = cx
                .state
                .economy
                .purses
                .get(&being)
                .copied()
                .unwrap_or(Money::ZERO);
            out.push(Mutation::SetBeingPurse {
                id: being,
                value: Money::new(current.get().saturating_add(amount)),
            });
        }
        written += 1;
    }
    Ok(total)
}

/// 让一个大型派系遭遇党争。
fn write_factionalism(
    cx: &SystemContext<'_>,
    ledger: &BureaucracyLedger,
    day: u32,
    year_start_day: u32,
    days_per_year: u32,
    kinds: &BureaucracyKinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if bureaucracy::MAX_FACTIONALISM_PER_TICK == 0 {
        return Ok(());
    }
    let factions = crate::politics::factions(cx.state);
    if factions.len() < bureaucracy::FACTIONALISM_MIN_FACTIONS {
        return Ok(());
    }
    let Some(subject) = crate::politics::world_subject(cx.state) else {
        // 派系级的事实需要一个世界区域来挂靠。
        return Ok(());
    };
    let mut written = 0usize;
    for faction in factions {
        if written >= bureaucracy::MAX_FACTIONALISM_PER_TICK {
            break;
        }
        if ledger.factionalism_in_year(faction, year_start_day, days_per_year) {
            continue;
        }
        let members = crate::society::faction_members(cx.state, faction);
        if members == 0 {
            continue;
        }
        let mut stream = cx.rng.stream(faction, Purpose::Faction);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > bureaucracy::FACTIONALISM_PROBABILITY_BP {
            continue;
        }
        let casualties_roll = draw(&mut stream)?;
        let casualties =
            u16::try_from(i64::from(casualties_roll).rem_euclid(i64::from(members))).unwrap_or(0);
        let fact = Factionalism {
            faction,
            casualties,
            day,
        };
        push(out, &kinds.factionalism, subject, fact.to_payload());
        written += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(SYSTEM_ID.get(), 28);
        assert_eq!(META.id.get(), 28);
    }

    #[test]
    fn the_corruption_rules_decide_who_steals_and_how_much() {
        use world_domain::{EntityKind, Tick};

        use crate::state::WorldState;
        use crate::system::RngScope;

        // 三个官员，一份有钱的国库。
        let mut ledger = BureaucracyLedger::default();
        for counter in 1..=3u128 {
            let being = EntityId::from_parts(EntityKind::Being, counter).expect("test id");
            ledger.offices.insert(
                being,
                Appointment {
                    being,
                    grade: 3,
                    path: OfficePath::Court,
                    day: 0,
                },
            );
        }
        let mut base = WorldState::default();
        base.polity.treasury = Money::new(10_000);
        let kinds = kinds().expect("kinds resolve");

        // 一次运行：返回写了几个贪腐事实，以及每个未被查获的官员钱包记了多少。
        let steal = |rules: crate::rules::WorldRules| -> (usize, Vec<i64>) {
            let mut state = base.clone();
            state.rules = rules;
            let tick = Tick::new(1);
            let cx = SystemContext {
                state: &state,
                tick,
                rng: RngScope::new(9, SYSTEM_ID, tick),
                events: &[],
            };
            let mut out = ChangeSet::new();
            write_corruption(&cx, &ledger, 0, 0, 360, &kinds, &mut out).expect("no error");
            let facts = out
                .as_slice()
                .iter()
                .filter(|mutation| matches!(mutation, Mutation::AppendEvent { .. }))
                .count();
            let purses = out
                .as_slice()
                .iter()
                .filter_map(|mutation| match mutation {
                    Mutation::SetBeingPurse { value, .. } => Some(value.get()),
                    _ => None,
                })
                .collect();
            (facts, purses)
        };

        // 默认规则：一 tick 最多两桩，且金额落在十到五十之间。
        let (facts, purses) = steal(crate::rules::WorldRules::default());
        assert!(facts <= 2, "一 tick 最多两桩，实际 {facts}");
        assert!(
            purses.iter().all(|value| (10..=50).contains(value)),
            "金额必须在十到五十之间：{purses:?}"
        );

        // 概率调到零：一个都不偷。
        let never = crate::rules::WorldRules {
            corruption_probability_bp: world_domain::BasisPoints::new(0),
            ..crate::rules::WorldRules::default()
        };
        assert_eq!(steal(never).0, 0, "概率为零就不该有贪腐");

        // 概率拉满、金额钉死：三个人都偷，每笔都是四十二。
        let always = crate::rules::WorldRules {
            corruption_probability_bp: world_domain::BasisPoints::new(10_000),
            corruption_min_amount: 42,
            corruption_max_amount: 42,
            max_corruption_per_tick: 3,
            ..crate::rules::WorldRules::default()
        };
        let (facts, purses) = steal(always);
        assert_eq!(facts, 3, "概率拉满时三个人都要伸手");
        assert!(
            purses.iter().all(|value| *value == 42),
            "金额规则钉死四十二：{purses:?}"
        );

        // 一 tick 只能偷一次：概率再高也只写一桩。
        let mut one = always;
        one.max_corruption_per_tick = 1;
        assert_eq!(steal(one).0, 1, "一 tick 的上限压到一，就只能偷一次");

        // 上限压到零：整块关掉。
        let mut never_again = always;
        never_again.max_corruption_per_tick = 0;
        assert_eq!(steal(never_again).0, 0, "上限定为零就整块关掉");
    }

    #[test]
    fn the_system_writes_the_chronicle_the_purse_and_the_treasury() {
        // 通过局部变量读取，使断言守住常量而非重述它。
        let writes = META.writes;
        let parallel_safe = META.parallel_safe;
        let cadence = META.cadence;
        // JOB-0108 起「偷」不再是只能从国库扣掉一个数的记账：赃款要落进贪官的钱包，
        // 所以写面多出 Economy 与 Polity 两个镜头。
        assert_eq!(
            writes,
            &[StateLens::Narrative, StateLens::Economy, StateLens::Polity]
        );
        assert!(!parallel_safe);
        assert_eq!(cadence, Cadence::EVERY_TICK);
    }
}
