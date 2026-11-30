//! `religion`（id 25）：教派、皈依、冲突、神化与达摩纪元。
//!
//! # 本系统是什么，不是什么
//!
//! 这是 [`crate::religion`] 的外壳。该模块拥有记录模型、各张表与
//! 概率曲线；本系统决定某个 tick 写入*哪条*记录。
//!
//! 它不给聚落信仰分数，也不给 being 虔诚字段。[`crate::state::Being`]
//! 只有饥饿、精力与位置，没有别的，因此移植从状态确实携带的内容推导输入：
//! 精力代替智慧（[`religion::wisdom_of`]），空粮仓
//! 代替旧引擎的瘟疫年（[`religion::famine`]），强大的派系
//! 代替民间动荡（[`religion::dharma_signal`]）。其余一切都是事实。
//!
//! # 该能力据以评判的两项性质
//!
//! **教派冲突不重复** — a pair of opposed sects may be narrated once per local year, and the
//! 对此的记忆是对已提交日志的一次折叠（[`religion::ReligionLedger::conflicted`]），
//! 而不是重启就会丢失的可变集合。该事实还携带其年份，因此审计者
//! 无需知道历法就能校验规则。
//!
//! **信仰状态可追溯** — the belief of a region on any day is
//! [`religion::ReligionLedger::belief_in`]，对创教与皈依事实的纯查询。
//! 没有任何东西写回，因此回放会得到相同的信仰。
//!
//! # 一个 tick 内的事务顺序
//!
//! 1. **达摩** —— 当世界的信号变化时纪元轮转，每 tick至多一次。
//! 2. **创教** —— 有人群的区域可以创立信仰，每区域每年至多一次。
//! 3. **皈依** —— 已有教派可以扩张势力，每教派每年至多一次。
//! 4. **冲突** —— 两个对立且竞争的教派可能被叙写，每年至多一次。
//! 5. **神化** —— 已死亡的 being 可以升格，每 tick 至多一次。
//!
//! 达摩排在最前，因为本 tick 创教的事实应当已经在它们诞生的纪元下
//! 被读取；神化排在最后，因为它回应的是需求系统在同一 tick 更早处
//! 或任何更早 tick 提交的死亡。
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 `HashMap`。区域、教派与 being 按标识符升序
//! 访问，唯一的随机性是系统自身的 [`world_rng`] 流，按区域或
//! 按 being 取键。每个循环都设有上限。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::religion::{self, Deity, DharmaShift, ReligionLedger};
use crate::system::{System, SystemContext};

/// 宗教系统的注册表 id。
pub const SYSTEM_ID: SystemId = SystemId::new(25);

/// 信仰的复查频率：每 tick一次，因此死亡在发生当天就被看到。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持同步。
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

/// 一个完整的基点刻度，用于与 `*_BP` 概率比较的掷骰。
const BP_SCALE: u32 = 10_000;

/// 全新教派起始的影响力，尚未加上掷骰的扩散量。
///
/// 旧引擎的 `20 + floor(rand * 15)`。
pub const FOUNDING_INFLUENCE_BASE: u8 = 20;

/// 全新教派起始的区域影响力，尚未加上掷骰的扩散量。
///
/// 旧引擎的 `25 + floor(rand * 15)`。
pub const FOUNDING_REGION_BASE: u8 = 25;

/// 创教掷骰的扩散宽度。
pub const FOUNDING_SPREAD: i32 = 15;

/// 宗教系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct ReligionSystem;

impl ReligionSystem {
    /// 一个新的宗教系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ReligionSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let sect_kind = resolve(religion::sect_founded_kind())?;
        let conversion_kind = resolve(religion::conversion_kind())?;
        let conflict_kind = resolve(religion::conflict_kind())?;
        let deity_kind = resolve(religion::deity_kind())?;
        let dharma_kind = resolve(religion::dharma_kind())?;

        let day = crate::culture::day_of(cx.state, now);
        let year = crate::culture::year_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 {
            // 没有历法，这里的一切都无法按年引用，因此这里的一切都不成立。
            return Ok(());
        }
        let ledger = religion::ledger(cx.state, now);

        // 本模块的每条规则都按当地年引用，因此整个系统只在当地日的
        // 第一个 tick 工作，其余二十三个 tick 不动。没有这道门，
        // 一年百分之十五的概率会每 tick 掷一次，在第一个季节结束前
        // 就变成必然。
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        write_dharma(cx, &ledger, day, &dharma_kind, out);

        write_foundings(cx, &ledger, day, days_per_year, &sect_kind, out)?;

        write_conversions(cx, &ledger, day, days_per_year, &conversion_kind, out)?;

        write_conflicts(cx, &ledger, day, year, days_per_year, &conflict_kind, out);

        write_deifications(cx, &ledger, day, &deity_kind, out)?;

        Ok(())
    }
}

/// 解析事实种类，把命名失败转成系统错误。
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

/// 从 `stream` 抽取一次基点掷骰，返回规则使用的 `i32`。
fn draw(stream: &mut world_rng::RngStream) -> Result<i32, SystemError> {
    let roll = stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    Ok(i32::try_from(roll).unwrap_or(i32::MAX))
}

/// 起始影响力：`base` 加上掷骰的扩散量，夹取到模块刻度。
fn spread(base: u8, roll: i32) -> u8 {
    let span = roll.rem_euclid(FOUNDING_SPREAD);
    let scaled = u8::try_from(span).unwrap_or(0);
    base.saturating_add(scaled).min(religion::MAX_INFLUENCE)
}

/// 当世界的信号如此指示时轮转达摩纪元。
fn write_dharma(
    cx: &SystemContext<'_>,
    ledger: &ReligionLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    if religion::MAX_DHARMA_PER_TICK == 0 {
        return;
    }
    let Some(subject) = religion::world_subject(cx.state) else {
        return;
    };
    let phase = ledger.phase();
    let signal = religion::dharma_signal(cx.state);
    let Some(next) = religion::dharma_transition(phase, signal) else {
        return;
    };
    // 该表是 (phase, signal) 的函数，且从不返回传入的 phase，因此
    // 这不会死循环；这道守卫是为了将来某张返回同一 phase 的表
    // 不会叙写一次并未发生的轮转。
    if next == phase {
        return;
    }
    let shift = DharmaShift { phase: next, day };
    push(out, kind, subject, shift.to_payload());
}

/// 让有人群的区域创立信仰，每区域每年至多一次。
fn write_foundings(
    cx: &SystemContext<'_>,
    ledger: &ReligionLedger,
    day: u32,
    days_per_year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if religion::MAX_SECTS_PER_TICK == 0 {
        return Ok(());
    }
    let dharma_ending = ledger.phase() == religion::DharmaPhase::Declining;
    let famine = religion::famine(cx.state);
    let total_influence = ledger.total_influence(days_per_year, day);
    let chance = religion::founding_chance_bp(dharma_ending, famine, total_influence);
    let mut written = 0usize;
    for (region, crowd) in religion::founding_candidates(cx.state, ledger) {
        if written >= religion::MAX_SECTS_PER_TICK {
            break;
        }
        if ledger.region_founded_this_year(region, days_per_year, day) {
            continue;
        }
        let Some(founder) = religion::founder_in(cx.state, region) else {
            continue;
        };
        let mut stream = cx.rng.stream(region, Purpose::Religion);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > chance {
            continue;
        }
        let influence_roll = draw(&mut stream)?;
        let region_roll = draw(&mut stream)?;
        let _ = crowd;
        let sect = religion::Sect {
            sect_id: religion::sect_id_for(day, region),
            founder,
            region,
            alignment: religion::alignment_for(founder),
            influence: spread(FOUNDING_INFLUENCE_BASE, influence_roll),
            region_influence: spread(FOUNDING_REGION_BASE, region_roll),
            founded_day: day,
        };
        // 创教归档在其发生的区域之下：区域才是为信仰
        // 付出代价的主体，且无论其创立者是否还活着它都存在。
        push(out, kind, region, sect.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

/// 让已有教派扩张势力，每教派每年至多一次。
fn write_conversions(
    cx: &SystemContext<'_>,
    ledger: &ReligionLedger,
    day: u32,
    days_per_year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if religion::MAX_CONVERSIONS_PER_TICK == 0 {
        return Ok(());
    }
    let dharma_ending = ledger.phase() == religion::DharmaPhase::Declining;
    let famine = religion::famine(cx.state);
    let mut written = 0usize;
    for (sect_id, region) in religion::conversion_candidates(ledger, day) {
        if written >= religion::MAX_CONVERSIONS_PER_TICK {
            break;
        }
        if ledger.converted_this_year(sect_id, days_per_year, day) {
            continue;
        }
        let crowd = religion::crowd_in(cx.state, region);
        let chance = religion::conversion_chance_bp(dharma_ending, famine, crowd);
        let mut stream = cx.rng.stream(region, Purpose::Religion);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > chance {
            continue;
        }
        let gain_roll = draw(&mut stream)?;
        let gain = religion::conversion_gain(gain_roll);
        if gain == 0 {
            continue;
        }
        let conversion = religion::Conversion {
            sect_id,
            region,
            gain,
            day,
        };
        push(out, kind, region, conversion.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

/// 叙写两个对立且竞争的教派之间的冲突，每对每年至多一次。
fn write_conflicts(
    cx: &SystemContext<'_>,
    ledger: &ReligionLedger,
    day: u32,
    year: u32,
    days_per_year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    if religion::MAX_CONFLICTS_PER_TICK == 0 {
        return;
    }
    for conflict in religion::conflict_candidates(cx.state, ledger, days_per_year, day, year) {
        // 冲突归档在两个教派竞争所在的区域之下，那才是可以被争夺的
        // 实体。
        push(out, kind, conflict.region, conflict.to_payload());
    }
}

/// 若一个已死亡 bein 的 standing 与其教派的诉求足够，就让它升格。
fn write_deifications(
    cx: &SystemContext<'_>,
    ledger: &ReligionLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if religion::MAX_DEITIES_PER_TICK == 0 {
        return Ok(());
    }
    if ledger.deities.len() >= religion::MAX_DEITIES {
        return Ok(());
    }
    let mut written = 0usize;
    for being in cx.state.society.beings.values() {
        if written >= religion::MAX_DEITIES_PER_TICK {
            break;
        }
        // 只有死者可以神化，且只能一次：后半句正是账本中永久
        // 神化映射的作用，因此重启无法让同一位先祖第二次升天。
        if being.alive || ledger.is_deified(being.id) {
            continue;
        }
        let carrier = ledger.sect_founded_by(being.id);
        let wisdom = religion::wisdom_of(being.energy.get());
        let chance = religion::deify_probability_bp(carrier.is_some(), wisdom);
        let mut stream = cx.rng.stream(being.id, Purpose::Religion);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > chance {
            continue;
        }
        let deity = Deity {
            being: being.id,
            sect_id: carrier.map_or(religion::NO_SECT, |sect| sect.sect_id),
            day,
        };
        push(out, kind, being.id, deity.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use world_domain::{
        BasisPoints, EntityKind, EventEnvelope, EventId, Grams, Payload, Tick, WorldId,
    };

    use super::*;
    use crate::applier::{ApplyContext, apply};
    use crate::state::{Being, Location, Region, WorldState};
    use crate::system::RngScope;

    const TICKS_PER_DAY: u64 = 24;

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("test region")
    }

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("test being")
    }

    fn place(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Location, counter).expect("test location")
    }

    fn world(beings: &[(u128, i32, bool)]) -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 250;
        state.meta.clock.day_length_ticks = u32::try_from(TICKS_PER_DAY).expect("day");
        state.meta.clock.days_per_year = 360;
        let north = region(1);
        state.physical.regions.insert(
            north,
            Region {
                id: north,
                name: "north".to_string(),
                climate_code: 8,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            },
        );
        let town = place(1);
        state.physical.locations.insert(
            town,
            Location {
                id: town,
                region: north,
                name: "town".to_string(),
                food_stock: Grams::new(800),
                food_capacity: Grams::new(1_000),
                regen_per_tick: Grams::new(1),
            },
        );
        for (counter, energy, alive) in beings {
            let id = being(*counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("being-{counter}"),
                    location: town,
                    hunger: BasisPoints::new(1_000),
                    energy: BasisPoints::new(*energy),
                    alive: *alive,
                },
            );
        }
        state
    }

    fn run_once(state: &mut WorldState, system: &ReligionSystem) {
        let tick = state.meta.tick;
        let out = {
            let cx = SystemContext {
                state,
                tick,
                rng: RngScope::new(state.meta.world_seed, system.meta().id, tick),
                events: &[],
            };
            let mut changes = ChangeSet::default();
            system.run(&cx, &mut changes).expect("run");
            changes
        };
        apply(
            state,
            &out,
            &ApplyContext::new(tick, SYSTEM_ID, Stage::ResolveDomains),
        )
        .expect("apply");
        state.meta.tick = tick.next();
    }

    fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
        let sequence = state.narrative.next_sequence;
        let event = EventEnvelope::new(
            EventId::new(format!("evt_{}", sequence.get())).expect("event id"),
            WorldId::from_bytes([0; 16]),
            state.meta.tick,
            sequence,
            KindId::new(kind).expect("kind"),
            EventActor::System(SYSTEM_ID),
            subject,
            Payload::new(payload),
            None,
        );
        state.narrative.next_sequence = sequence.checked_next().expect("sequence");
        state.narrative.events.push(event);
    }

    fn facts<'a>(state: &'a WorldState, kind: &str) -> Vec<&'a EventEnvelope> {
        state
            .narrative
            .events
            .iter()
            .filter(|event| event.kind().as_str() == kind)
            .collect()
    }

    #[test]
    fn the_system_id_is_the_next_free_one() {
        assert_eq!(SYSTEM_ID.get(), 25);
        assert_eq!(META.stage, Stage::ResolveDomains);
        assert_eq!(META.writes, &[StateLens::Narrative]);
    }

    #[test]
    fn the_registry_accepts_the_religion_system_and_it_stays_serial() {
        let registry = crate::registry::SystemRegistry::new(vec![Box::new(ReligionSystem::new())])
            .expect("the religion descriptor is valid");
        assert_eq!(registry.len(), 1);
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::ResolveDomains);
        assert_eq!(meta.cadence.ticks(), 1);
        assert!(
            !meta.parallel_safe,
            "religion writes the shared narrative log, so it cannot run beside another system"
        );
    }

    #[test]
    fn nothing_is_written_off_the_first_tick_of_a_day() {
        // 日门：tick 为一的世界不是某一天的第一个 tick，因此即便
        // 一个必定被神化的 being 也仍是凡人。
        let mut state = world(&[(1, 10_000, false)]);
        state.meta.tick = Tick::new(1);
        let system = ReligionSystem::new();
        run_once(&mut state, &system);
        assert!(facts(&state, religion::EVENT_KIND_DEITY_ASCENDED).is_empty());
    }

    #[test]
    fn only_the_first_tick_of_a_day_can_narrate_a_year_rule() {
        // 日门是“一年一次”与“每 tick一次”之间的区别。达摩分支
        // 是确定性的那个：一个没有记录纪元的饥荒世界必定会在
        // 第一个机会轮转，因此事实出现在何处恰好说明了门在哪里。
        let mut state = world(&[(1, 10_000, true)]);
        state.meta.clock.days_per_year = 360;
        let town = place(1);
        state
            .physical
            .locations
            .get_mut(&town)
            .expect("the town")
            .food_stock = Grams::ZERO;
        let system = ReligionSystem::new();

        // tick 一不是其当地日的第一个 tick，因此年度规则不得触发。
        state.meta.tick = Tick::new(1);
        run_once(&mut state, &system);
        assert!(
            facts(&state, religion::EVENT_KIND_DHARMA).is_empty(),
            "a tick that is not the first of its day must narrate no year rule"
        );

        // 次日第一个 tick 是第一个机会，且必须抓住它。
        state.meta.tick = Tick::new(TICKS_PER_DAY);
        run_once(&mut state, &system);
        assert_eq!(
            facts(&state, religion::EVENT_KIND_DHARMA).len(),
            1,
            "the first tick of a day is where a year rule is allowed to fire"
        );

        // 之后各天的其他每个 tick 都保持沉默：门是门，不是提示。
        for _ in 0..(TICKS_PER_DAY * 3) {
            let before = facts(&state, religion::EVENT_KIND_DHARMA).len();
            let tick = state.meta.tick;
            run_once(&mut state, &system);
            if !crate::tick::is_first_tick_of_day(&state, tick) {
                assert_eq!(
                    before,
                    facts(&state, religion::EVENT_KIND_DHARMA).len(),
                    "tick {} is not the first of its day, so no year rule may fire there",
                    tick.get()
                );
            }
        }
    }

    #[test]
    fn a_dead_founder_is_deified_exactly_once() {
        let mut state = world(&[(1, 10_000, false)]);
        let system = ReligionSystem::new();
        for _ in 0..(TICKS_PER_DAY * 400) {
            run_once(&mut state, &system);
        }
        let ascended = facts(&state, religion::EVENT_KIND_DEITY_ASCENDED);
        assert_eq!(ascended.len(), 1, "a being ascends at most once");
        assert_eq!(ascended[0].subject(), being(1));
        let deity = Deity::from_event(ascended[0]).expect("deity payload");
        assert_eq!(deity.being, being(1));
        assert_eq!(deity.sect_id, religion::NO_SECT);
    }

    #[test]
    fn a_founding_is_filed_under_the_region_and_names_a_living_founder() {
        let mut state = world(&[(1, 10_000, true), (2, 9_000, true), (3, 8_000, true)]);
        let system = ReligionSystem::new();
        for _ in 0..(TICKS_PER_DAY * 4_000) {
            run_once(&mut state, &system);
        }
        let founded = facts(&state, religion::EVENT_KIND_SECT_FOUNDED);
        assert!(!founded.is_empty(), "a crowded region founds a faith");
        for event in founded {
            assert_eq!(event.subject().raw(), region(1).raw());
            let sect = religion::Sect::from_event(event).expect("sect payload");
            assert_eq!(sect.region, region(1));
            assert!(sect.influence >= FOUNDING_INFLUENCE_BASE);
            assert!(sect.influence <= religion::MAX_INFLUENCE);
            assert!(sect.region_influence >= FOUNDING_REGION_BASE);
        }
    }

    #[test]
    fn a_region_founds_at_most_one_sect_per_local_year() {
        let mut state = world(&[(1, 10_000, true), (2, 9_000, true), (3, 8_000, true)]);
        let system = ReligionSystem::new();
        for _ in 0..(TICKS_PER_DAY * 360) {
            run_once(&mut state, &system);
        }
        let ledger = religion::ledger(&state, state.meta.tick);
        let mut per_year: Vec<u32> = ledger
            .sects
            .values()
            .map(|sect| religion::year_of_day(360, sect.founded_day))
            .collect();
        per_year.sort_unstable();
        per_year.dedup();
        assert_eq!(
            per_year.len(),
            ledger.sects.len(),
            "a second sect in one year would share a founding year"
        );
    }

    #[test]
    fn a_conflict_pair_is_narrated_at_most_once_a_year() {
        let mut state = world(&[(1, 10_000, true)]);
        // 两个对立的教派，都在同一区域内势力强大。
        for (sect_id, alignment) in [
            (7u64, religion::Alignment::Righteous),
            (9u64, religion::Alignment::Wicked),
        ] {
            plant(
                &mut state,
                religion::EVENT_KIND_SECT_FOUNDED,
                region(1),
                religion::Sect {
                    sect_id,
                    founder: being(1),
                    region: region(1),
                    alignment,
                    influence: 60,
                    region_influence: 60,
                    founded_day: 0,
                }
                .to_payload(),
            );
        }
        let system = ReligionSystem::new();
        for _ in 0..(TICKS_PER_DAY * 40) {
            run_once(&mut state, &system);
        }
        let conflicts = facts(&state, religion::EVENT_KIND_CONFLICT);
        let mut keys: Vec<(u64, u64, u32)> = conflicts
            .iter()
            .filter_map(|event| religion::Conflict::from_event(event))
            .map(|conflict| (conflict.a, conflict.b, conflict.year))
            .collect();
        keys.sort_unstable();
        let mut deduped = keys.clone();
        deduped.dedup();
        assert!(!keys.is_empty(), "opposed competitive sects must fight");
        assert_eq!(keys, deduped, "a pair must be narrated at most once a year");
    }
}
