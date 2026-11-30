//! `customs`（id 26）：地区风俗、禁忌、葬礼仪式与语言。
//!
//! # 这个系统是什么，不是什么
//!
//! 这是 [`crate::customs`] 外面的一层壳。记录模型和表由该模块拥有；
//! 本系统决定在某个 tick 上*哪条*记录会被写入。
//!
//! region 没有文化字段，being 也没有族群字段，两者都不允许长出这样的字段。
//! 因此一个 region 的风俗是**其身份的纯函数**
//! （[`crate::customs::customs_for`]），本系统的职责只是把这个推导发布成
//! 一条 fact，且在首次能算出时。语言同理：方言由
//! region 推导而来，文字则只会沿着七级阶梯向上移动。
//!
//! # 衡量这项能力的两个性质
//!
//! **区域/族群映射完整** — [`crate::customs::missing_regions`] and
//! 查询就是 [`crate::customs::undescribed_languages`]；它为空恰好等价于
//! state 里每个 region 都拥有这两条记录。由于记录是对 region 的推导，
//! 获得记录的 region 不会自相矛盾。
//!
//! **违反事件有界** — a being may break at most one taboo per local year
//! （[`crate::customs::CustomsLedger::violated_in`]），本系统另外把单个 tick 的上限设为
//! [`crate::customs::MAX_TABOO_VIOLATIONS_PER_TICK`]。两个上界都是对日志的折叠，因此
//! 重启也无法绕过它们偷带进第二次违规。
//!
//! # 一个 tick 内的事务顺序
//!
//! 1. **仪式** —— 每一次死亡都会得到其 region 规定的葬礼仪式，且只一次。
//! 2. **风俗** —— 尚无风俗的 region 会得到它，每个 tick 最多一个 region。
//! 3. **语言** —— 尚无语言的 region 得到其初始记录；年度掷骰
//!    成功的 region 会改革自己的文字。
//! 4. **违规** —— 在某个季节的第一天，being 可能打破一条禁忌。
//!
//! 仪式排在最前，且在**每个** tick 都运行，而不只是某天的第一个 tick：仪式回应的是
//! needs 系统已提交的一次死亡，而死亡不是需要门控的概率。
//! 其余三个分支都受门控。
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 `HashMap`。region 与 being 按标识符升序访问，
//! 唯一的随机性来自系统自己的 [`world_rng`] 流，按 region 或按
//! being 作为键。每个循环都有上限。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::customs::{
    self, CustomsLedger, LanguageCause, LanguageShift, RegionCustoms, Rite, TabooViolation,
};
use crate::error::SystemError;
use crate::system::{System, SystemContext};

/// 风俗系统的注册 id。
pub const SYSTEM_ID: SystemId = SystemId::new(26);

/// 风俗的检查频率：每个 tick 一次，因此死亡当天就能得到仪式。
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

/// 一个完整的基点尺度，用于与 `*_BP` 概率比较的掷骰。
const BP_SCALE: u32 = 10_000;

/// 风俗系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct CustomsSystem;

impl CustomsSystem {
    /// 一个新的风俗系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for CustomsSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let customs_kind = resolve(customs::region_customs_kind())?;
        let violation_kind = resolve(customs::taboo_violated_kind())?;
        let rite_kind = resolve(customs::rite_kind())?;
        let language_kind = resolve(customs::language_kind())?;

        let day = crate::culture::day_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        let ledger = customs::ledger(cx.state, now);

        // 仪式不是概率：它回应的是同一 tick 内更早提交的死亡 fact，
        // 因此每个 tick 都运行，从不等待门控。
        write_rites(cx, &ledger, day, &rite_kind, out);

        // 以下一切都以本地年或本地季节为计量，因此只在本地日的第一个
        // tick 上工作，其余二十三个 tick 不动。若没有这道门控，
        // 一年百分之五的概率会被每个 tick 掷一次，一天之内就变成必然。
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        write_customs(cx, &ledger, day, &customs_kind, out);

        if days_per_year != 0 {
            write_languages(cx, &ledger, day, days_per_year, &language_kind, out)?;

            write_violations(cx, &ledger, now, day, days_per_year, &violation_kind, out)?;
        }

        Ok(())
    }
}

/// 解析一个 fact kind，把命名失败转成系统错误。
fn resolve(source: Result<KindId, world_domain::DomainError>) -> Result<KindId, SystemError> {
    source.map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

/// 推送一条关于 `subject`、携带 `payload` 的 fact。
fn push(out: &mut ChangeSet, kind: &KindId, subject: EntityId, payload: Vec<u8>) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(payload)),
    });
}

/// 从 `stream` 掷一次基点，得到规则所需的 `i32`。
fn draw(stream: &mut world_rng::RngStream) -> Result<i32, SystemError> {
    let roll = stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    Ok(i32::try_from(roll).unwrap_or(i32::MAX))
}

/// 为本次 tick 的每一次死亡按其 region 的规定举行仪式，每个 being 一次。
fn write_rites(
    cx: &SystemContext<'_>,
    ledger: &CustomsLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    let mut deaths: Vec<EntityId> = crate::life::deaths_this_tick(cx.events)
        .into_iter()
        .map(|event| event.subject())
        .collect();
    deaths.sort_unstable();
    deaths.dedup();
    let mut written = 0usize;
    for deceased in deaths {
        if written >= customs::MAX_RITES_PER_TICK {
            break;
        }
        // 仪式只写一次。账本是“谁已有仪式”的永久记录，因此重启
        // 无法把同一个 being 埋葬两次。
        if ledger.has_rite(deceased) {
            continue;
        }
        let Some(region) = customs::region_of_being(cx.state, deceased) else {
            continue;
        };
        let rite = customs::customs_for(region).funeral;
        let record = Rite {
            being: deceased,
            region,
            rite,
            mourning_days: customs::mourning_days(rite),
            day,
        };
        // 死者就是 subject：仪式关于这个 being，而这个 being 在死后
        // 仍是已知实体（死去的 being 会为历史留存）。
        push(out, kind, deceased, record.to_payload());
        written = written.saturating_add(1);
    }
}

/// 为一个尚无风俗的 region 发布风俗，每个 tick 最多一个 region。
fn write_customs(
    cx: &SystemContext<'_>,
    ledger: &CustomsLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    let mut written = 0usize;
    for region in customs::missing_regions(cx.state, ledger) {
        if written >= customs::MAX_CUSTOMS_PER_TICK {
            break;
        }
        let mut record = customs::customs_for(region);
        record.day = day;
        push(out, kind, region, record.to_payload());
        written = written.saturating_add(1);
    }
}

/// 给 region 赋予语言，并让已有语言的 region 改革其文字。
fn write_languages(
    cx: &SystemContext<'_>,
    ledger: &CustomsLedger,
    day: u32,
    days_per_year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    for region in customs::undescribed_languages(cx.state, ledger) {
        if written >= customs::MAX_LANGUAGE_PER_TICK {
            break;
        }
        let record = LanguageShift {
            region,
            dialect: customs::dialect_for(region),
            script: customs::initial_script_for(region),
            cause: LanguageCause::Established,
            day,
        };
        push(out, kind, region, record.to_payload());
        written = written.saturating_add(1);
    }
    if written >= customs::MAX_LANGUAGE_PER_TICK {
        return Ok(());
    }
    // 语言只在其 region 自己的年度之日演化：每天都掷会把
    // 旧引擎一年百分之五的概率变成必然。
    let day_of_year = crate::culture::day_of_year(cx.state, cx.tick);
    for (region, current) in ledger.languages.iter() {
        if written >= customs::MAX_LANGUAGE_PER_TICK {
            break;
        }
        if current.script >= customs::SCRIPT_CODE_MAX {
            continue;
        }
        let roll_day = (region.raw() as u32) % days_per_year.max(1);
        if day_of_year != roll_day {
            continue;
        }
        let mut stream = cx.rng.stream(*region, Purpose::Culture);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > customs::LANGUAGE_EVOLVE_BP {
            continue;
        }
        let record = LanguageShift {
            region: *region,
            dialect: current.dialect,
            script: customs::next_script(current.script),
            cause: LanguageCause::Reform,
            day,
        };
        push(out, kind, *region, record.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

/// 在某个季节的第一天，让一个 being 打破其 region 的一条禁忌。
fn write_violations(
    cx: &SystemContext<'_>,
    ledger: &CustomsLedger,
    now: world_domain::Tick,
    day: u32,
    days_per_year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if customs::MAX_TABOO_VIOLATIONS_PER_TICK == 0 {
        return Ok(());
    }
    // 旧引擎每季扫描一次。本地日历中的季节边界正是
    // 让每季一次的概率不会被一年掷四百八十次的原因。
    let day_of_year = crate::culture::day_of_year(cx.state, now);
    if !day_of_year.is_multiple_of(customs::DAYS_PER_SEASON) {
        return Ok(());
    }
    let year_start_day = day.saturating_sub(day_of_year);
    let mut written = 0usize;
    for being in cx.state.society.beings.values() {
        if written >= customs::MAX_TABOO_VIOLATIONS_PER_TICK {
            break;
        }
        if !being.alive {
            continue;
        }
        let Some(region) = customs::region_of_being(cx.state, being.id) else {
            continue;
        };
        // 每个 being 每个本地年一次违规，由日志而非标志位来回答。
        if ledger.violated_in(being.id, year_start_day, days_per_year) {
            continue;
        }
        let mut stream = cx.rng.stream(being.id, Purpose::Culture);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > customs::TABOO_VIOLATION_BP {
            continue;
        }
        let record = ledger
            .customs_of(region)
            .unwrap_or_else(|| customs::customs_for(region));
        let taboos = record.taboos();
        if taboos.is_empty() {
            continue;
        }
        let pick = draw(&mut stream)?;
        let index =
            usize::try_from(pick.rem_euclid(i32::try_from(taboos.len()).unwrap_or(1))).unwrap_or(0);
        let Some(taboo) = taboos.get(index).copied() else {
            continue;
        };
        let violation = TabooViolation {
            being: being.id,
            region,
            taboo,
            day,
        };
        push(out, kind, being.id, violation.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

/// state 能推导出的某个 region 的风俗，供不想读日志的调用方使用。
#[must_use]
pub fn derived_customs(region: EntityId) -> RegionCustoms {
    customs::customs_for(region)
}

#[cfg(test)]
mod tests {
    use world_domain::{
        BasisPoints, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Grams, Payload,
        Tick, WorldId,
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

    fn world(regions: usize, beings: &[(u128, bool)]) -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 260;
        state.meta.clock.day_length_ticks = u32::try_from(TICKS_PER_DAY).expect("day");
        state.meta.clock.days_per_year = 360;
        for index in 1..=regions {
            let id = region(index as u128);
            state.physical.regions.insert(
                id,
                Region {
                    id,
                    name: format!("region-{index}"),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            );
            let town = place(index as u128);
            state.physical.locations.insert(
                town,
                Location {
                    id: town,
                    region: id,
                    name: format!("town-{index}"),
                    food_stock: Grams::new(800),
                    food_capacity: Grams::new(1_000),
                    regen_per_tick: Grams::new(1),
                },
            );
        }
        for (counter, alive) in beings {
            let id = being(*counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("being-{counter}"),
                    location: place(1),
                    hunger: BasisPoints::new(1_000),
                    energy: BasisPoints::new(8_000),
                    alive: *alive,
                },
            );
        }
        state
    }

    fn run_once(state: &mut WorldState, system: &CustomsSystem, events: &[EventEnvelope]) {
        let tick = state.meta.tick;
        let out = {
            let cx = SystemContext {
                state,
                tick,
                rng: RngScope::new(state.meta.world_seed, system.meta().id, tick),
                events,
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

    fn facts<'a>(state: &'a WorldState, kind: &str) -> Vec<&'a EventEnvelope> {
        state
            .narrative
            .events
            .iter()
            .filter(|event| event.kind().as_str() == kind)
            .collect()
    }

    fn death_event(subject: EntityId, tick: u64) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_died_{}", subject.raw())).expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::new(tick),
            EventSequence::new(1),
            KindId::new(crate::life::EVENT_KIND_DEATH).expect("kind"),
            EventActor::System(SystemId::new(2)),
            subject,
            Payload::new(Vec::new()),
            None,
        )
    }

    #[test]
    fn the_system_id_is_the_next_free_one() {
        assert_eq!(SYSTEM_ID.get(), 26);
        assert_eq!(META.stage, Stage::ResolveDomains);
        assert_eq!(META.writes, &[StateLens::Narrative]);
    }

    #[test]
    fn the_registry_accepts_the_customs_system_and_it_stays_serial() {
        let registry = crate::registry::SystemRegistry::new(vec![Box::new(CustomsSystem::new())])
            .expect("the customs descriptor is valid");
        assert_eq!(registry.len(), 1);
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::ResolveDomains);
        assert_eq!(meta.cadence.ticks(), 1);
        assert!(
            !meta.parallel_safe,
            "customs writes the shared narrative log, so it cannot run beside another system"
        );
    }

    #[test]
    fn every_region_gets_customs_and_a_language() {
        let mut state = world(3, &[(1, true)]);
        let system = CustomsSystem::new();
        for _ in 0..(TICKS_PER_DAY * 8) {
            run_once(&mut state, &system, &[]);
        }
        let ledger = customs::ledger(&state, state.meta.tick);
        assert!(customs::missing_regions(&state, &ledger).is_empty());
        assert!(customs::undescribed_languages(&state, &ledger).is_empty());
    }

    #[test]
    fn a_death_gets_the_rite_its_region_prescribes() {
        let mut state = world(1, &[(1, false)]);
        let system = CustomsSystem::new();
        let events = vec![death_event(being(1), state.meta.tick.get())];
        run_once(&mut state, &system, &events);
        let rites = facts(&state, customs::EVENT_KIND_RITE);
        assert_eq!(rites.len(), 1, "one death, one rite");
        let rite = Rite::from_event(rites[0]).expect("rite payload");
        assert_eq!(rite.being, being(1));
        assert_eq!(rite.region, region(1));
        assert_eq!(rite.rite, customs::customs_for(region(1)).funeral);
        assert_eq!(rite.mourning_days, customs::mourning_days(rite.rite));
    }

    #[test]
    fn a_rite_is_never_buried_twice() {
        let mut state = world(1, &[(1, false)]);
        let system = CustomsSystem::new();
        let events = vec![death_event(being(1), state.meta.tick.get())];
        run_once(&mut state, &system, &events);
        for _ in 0..(TICKS_PER_DAY * 2) {
            run_once(&mut state, &system, &events);
        }
        assert_eq!(facts(&state, customs::EVENT_KIND_RITE).len(), 1);
    }

    #[test]
    fn a_being_breaks_at_most_one_taboo_a_year() {
        let mut state = world(1, &[(1, true), (2, true), (3, true)]);
        let system = CustomsSystem::new();
        for _ in 0..(TICKS_PER_DAY * 365) {
            run_once(&mut state, &system, &[]);
        }
        let ledger = customs::ledger(&state, state.meta.tick);
        for being in [being(1), being(2), being(3)] {
            let mut days: Vec<u32> = ledger
                .violations
                .iter()
                .filter(|violation| violation.being == being)
                .map(|violation| violation.day / 360)
                .collect();
            days.sort_unstable();
            let mut deduped = days.clone();
            deduped.dedup();
            assert_eq!(days, deduped, "a being broke two taboos in one year");
        }
    }

    #[test]
    fn a_language_only_ever_climbs_the_ladder() {
        let mut state = world(1, &[(1, true)]);
        let system = CustomsSystem::new();
        for _ in 0..(TICKS_PER_DAY * 360 * 4) {
            run_once(&mut state, &system, &[]);
        }
        let ledger = customs::ledger(&state, state.meta.tick);
        let record = ledger.language_of(region(1)).expect("a language");
        assert!(record.script <= customs::SCRIPT_CODE_MAX);
        assert!(record.level() >= 1);
    }
}
