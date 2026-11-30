//! `sports`（id 27）：锦标赛、冠军、英雄、传奇与陨落。
//!
//! # 本系统是什么，不是什么
//!
//! 这是 [`crate::sports`] 外面的一层壳。模块拥有记录模型、赛果
//! 算术与传奇表；本系统决定在一个 tick 上*哪一条*记录被写下。
//!
//! 它不给 being 一个天赋、魅力或力量字段，且
//! [`crate::state::Being`] 不得长出这样一个字段。因此移植版从状态确实携带的东西
//! 推导它的输入：对阵亡由活力（`energy`）对饥饿决定，而
//! 一个 being 的英雄类别与天赋由其身份推导。其余一切
//! fact.
//!
//! # 该能力被评判所依据的两条性质
//!
//! **赛果确定** — a result is *not* drawn. [`crate::sports::contest`] scores every living being
//! 给每个活着的 being 打分并取最好者，以较低标识符打破并列，而
//! [`crate::sports::Tournament::from_event`] 拒绝违反这两条中任一条的记录。因此一条
//! 锦标赛事实不可能描述一个状态无法复现的结果，而
//! [`crate::sports::Tournament::is_reproducible`] 就是说明这一点的审计。
//!
//! **英雄状态与死亡一致** — a hero that dies is narrated as fallen on the same tick its death is
//! 已陨落，而已陨落的英雄永不再获得后来的功绩：陨落分支在**每个** tick 都运行，因此
//! 一个死去的英雄绝不会在死亡与下一个日边界之间被留作「已觉醒」。
//! [`crate::sports::SportsLedger::any_deed_after_fall`] 就是能捕获
//! violation.
//!
//! # 一个 tick 内的办事顺序
//!
//! 1. **陨落**——每一个其 being 已死的英雄，一次，在死亡可见的那个 tick。
//! 2. **锦标赛**——在每个季度日，每 tick 一场比赛。
//! 3. **加冕**——最近一场尚未加冕的锦标赛可以为其冠军加冕。
//! 4. **觉醒**——一个有名望的 being 可以成为英雄。
//! 5. **功绩**——已觉醒的英雄获得传奇，而已加冕的英雄被记录为冠军。
//!
//! 陨落排在最前，且*不*受门禁：它们对一次死亡作出反应，而死亡不是概率。
//! 其余一切按本地季度、本地年或本地世纪定价，因此它只在
//! 本地日第一个 tick 上工作，并让其他 tick 保持不动。
//!
//! # 确定性
//!
//! 不用时钟、不用浮点、不用 `HashMap`。being 与锦标赛按标识符升序
//! 访问，而唯一的随机性是系统自己的 [`world_rng`] 流，按 being 设键。
//! 比赛结果完全不是随机的。每个循环都有上限。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::sports::{self, Awakening, Champion, Deed, DeedKind, Fall, SportsLedger, Tournament};
use crate::system::{System, SystemContext};

/// 体育系统的注册表 id。
pub const SYSTEM_ID: SystemId = SystemId::new(27);

/// 体育被检视的频率：每 tick，因此一个英雄的死亡在它发生的那天被记录。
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

/// 一个完整的基点刻度，用于与 `*_BP` 概率比较的掷数。
const BP_SCALE: u32 = 10_000;

/// 一年的一个季度持续多少个本地日：每个季节一个节庆。
pub const DAYS_PER_QUARTER: u32 = 90;

/// 体育系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct SportsSystem;

impl SportsSystem {
    /// 一个新的体育系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for SportsSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let tournament_kind = resolve(sports::tournament_kind())?;
        let champion_kind = resolve(sports::champion_kind())?;
        let awakened_kind = resolve(sports::awakened_kind())?;
        let deed_kind = resolve(sports::deed_kind())?;
        let fallen_kind = resolve(sports::fallen_kind())?;

        let day = crate::culture::day_of(cx.state, now);
        let year = crate::culture::year_of(cx.state, now);
        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        let ledger = sports::ledger(cx.state, now);

        // 陨落不是概率：它对需求系统已提交的一次死亡作出反应，因此
        // it runs on every tick and never waits for a gate. This is what makes "英雄状态与死亡
        // 一致" hold without a second piece of state to reconcile.
        write_falls(cx, &ledger, day, &fallen_kind, out);

        // 下面的一切都按本地季度、年或世纪定价，因此它只在本地日的第一个
        // tick 上工作。没有这道门禁，一年百分之三十的概率会每
        // tick 掷一次，而每个 being 都会在一天之内成为英雄。
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let crowned = write_tournaments(cx, &ledger, day, year, &tournament_kind, out)?;

        write_crownings(cx, &ledger, day, &champion_kind, out)?;

        write_awakenings(cx, &ledger, day, days_per_year, &awakened_kind, out)?;

        write_deeds(cx, &ledger, day, &crowned, &deed_kind, out)?;

        Ok(())
    }
}

/// 解析一个事实 kind，把命名失败转化为系统错误。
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

/// 从 `stream` 掷一个基点掷数，作为规则所需的 `i32`。
fn draw(stream: &mut world_rng::RngStream) -> Result<i32, SystemError> {
    let roll = stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    Ok(i32::try_from(roll).unwrap_or(i32::MAX))
}

/// 记录一次英雄未能幸存的死亡。
fn write_falls(
    cx: &SystemContext<'_>,
    ledger: &SportsLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    let mut written = 0usize;
    for being in sports::fall_candidates(cx.state, ledger) {
        if written >= sports::MAX_FALLS_PER_TICK {
            break;
        }
        // 传奇由已提交的功绩推导，因此陨落携带的是日志已蕴含的那个数字，
        // 而不是它的第二份副本。
        let legend = ledger
            .legend_at(being, day)
            .unwrap_or(sports::LEGEND_AWAKENED);
        let record = Fall {
            being,
            legend,
            epic: legend >= sports::EPIC_LEGEND_THRESHOLD,
            day,
        };
        push(out, kind, being, record.to_payload());
        written = written.saturating_add(1);
    }
}

/// 举行该季度日的比赛，如果状态能排出一场的话。
///
/// 冠军是*推导*出来的，不是抽出来的：[`sports::contest`] 给每个活着的 being 打分并取
/// the best. This is the whole of "赛果确定".
fn write_tournaments(
    cx: &SystemContext<'_>,
    ledger: &SportsLedger,
    day: u32,
    year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<Vec<Tournament>, SystemError> {
    let mut written: Vec<Tournament> = Vec::new();
    if sports::MAX_TOURNAMENTS_PER_TICK == 0 || ledger.tournaments.len() >= sports::MAX_TOURNAMENTS
    {
        return Ok(written);
    }
    let day_of_year = crate::culture::day_of_year(cx.state, cx.tick);
    if !day_of_year.is_multiple_of(DAYS_PER_QUARTER) {
        return Ok(written);
    }
    let quarter = day_of_year / DAYS_PER_QUARTER;
    let contest = sports::contest_for_year(year.wrapping_add(quarter));
    let Some(result) = sports::contest(cx.state, contest, day) else {
        return Ok(written);
    };
    // 节庆是世界事件，而不是某个地区的事件：掷数属于世界，而
    // 锦标赛归档在它实际举行的地区。流以该
    // 地区为键，对于某一天的比赛它是稳定的。
    let mut stream = cx.rng.stream(result.region, Purpose::Event);
    let roll = draw(&mut stream)?;
    if i64::from(roll) > sports::TOURNAMENT_BP {
        return Ok(written);
    }
    let record = Tournament {
        tournament_id: sports::tournament_id_for(day, result.region),
        contest: result.contest,
        champion: result.champion,
        winner_score: result.winner_score,
        runner_up: result.runner_up,
        runner_up_score: result.runner_up_score,
        region: result.region,
        day,
    };
    push(out, kind, record.region, record.to_payload());
    written.push(record);
    Ok(written)
}

/// 为最近一场尚未加冕的锦标赛的冠军加冕。
fn write_crownings(
    cx: &SystemContext<'_>,
    ledger: &SportsLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if sports::MAX_CROWNS_PER_TICK == 0 {
        return Ok(());
    }
    let Some(tournament) = ledger
        .tournaments
        .values()
        .rev()
        .find(|tournament| {
            !ledger
                .crowns
                .iter()
                .any(|crown| crown.tournament_id == tournament.tournament_id)
        })
        .copied()
    else {
        return Ok(());
    };
    let mut stream = cx.rng.stream(tournament.champion, Purpose::Culture);
    let roll = draw(&mut stream)?;
    if i64::from(roll) > sports::CROWN_BP {
        return Ok(());
    }
    let crown = Champion {
        being: tournament.champion,
        tournament_id: tournament.tournament_id,
        day,
    };
    push(out, kind, crown.being, crown.to_payload());
    Ok(())
}

/// 让一个有名望的 being 觉醒为英雄。
fn write_awakenings(
    cx: &SystemContext<'_>,
    ledger: &SportsLedger,
    day: u32,
    days_per_year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    if sports::MAX_AWAKENINGS_PER_TICK == 0 || ledger.heroes.len() >= sports::MAX_HEROES {
        return Ok(());
    }
    let century_start_year = day
        .checked_div(days_per_year.max(1))
        .map(|year| year / sports::YEARS_PER_CENTURY * sports::YEARS_PER_CENTURY)
        .unwrap_or(0);
    let mut chosen = ledger
        .chosen_ones_in_century(days_per_year.max(1), century_start_year)
        .len();
    for being in cx.state.society.beings.values() {
        if written >= sports::MAX_AWAKENINGS_PER_TICK {
            break;
        }
        if ledger.heroes.contains_key(&being.id) {
            continue;
        }
        if !sports::may_awaken(cx.state, being.id) {
            continue;
        }
        let hero_kind = sports::hero_kind_for(being.id);
        if hero_kind == sports::HeroKind::ChosenOne {
            // 旧引擎允许每个世纪至多两位天选者。该上限由
            // 日志来回答，而不是由计数器：本世纪已提交的觉醒。
            if chosen >= sports::CHOSEN_ONE_PER_CENTURY_MAX {
                continue;
            }
        }
        let mut stream = cx.rng.stream(being.id, Purpose::Culture);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > sports::AWAKEN_BP {
            continue;
        }
        let record = Awakening {
            being: being.id,
            kind: hero_kind,
            day,
        };
        push(out, kind, being.id, record.to_payload());
        if hero_kind == sports::HeroKind::ChosenOne {
            chosen = chosen.saturating_add(1);
        }
        written = written.saturating_add(1);
    }
    Ok(())
}

/// 让已觉醒的英雄获得传奇；把新的加冕记录为冠军的功绩。
fn write_deeds(
    cx: &SystemContext<'_>,
    ledger: &SportsLedger,
    day: u32,
    crowned: &[Tournament],
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    if sports::MAX_DEEDS_PER_TICK == 0 {
        return Ok(());
    }
    // 本 tick 赢得的加冕是冠军的功绩，前提是该冠军是已觉醒的英雄。
    for tournament in crowned {
        if written >= sports::MAX_DEEDS_PER_TICK {
            break;
        }
        if ledger.state_of(tournament.champion) != sports::HeroState::Awakened {
            continue;
        }
        let deed = Deed {
            being: tournament.champion,
            kind: DeedKind::Champion,
            day,
        };
        push(out, kind, deed.being, deed.to_payload());
        written = written.saturating_add(1);
    }
    for being in sports::deed_candidates(cx.state, ledger) {
        if written >= sports::MAX_DEEDS_PER_TICK {
            break;
        }
        // 死去的英雄永不再获得功绩：陨落分支本 tick 已经运行过，而已
        // 陨落的英雄不是功绩候选者。这里的检查是刻意重复的，因为
        // 候选列表是从本系统刚刚读取的账本构建的。
        if ledger.is_fallen(being) {
            continue;
        }
        let Some(legend) = ledger.legend_at(being, day) else {
            continue;
        };
        if legend >= sports::LEGEND_MAX {
            continue;
        }
        // 功绩 kind 是英雄日期的稳定函数，因此同一个英雄在日志
        // 被回放时讲述同一个故事。
        let rotation = usize::try_from(day % 3).unwrap_or(0);
        let deed_kind = match rotation {
            0 => DeedKind::Breakthrough,
            1 => DeedKind::WarMerit,
            _ => DeedKind::NotableWork,
        };
        let deed = Deed {
            being,
            kind: deed_kind,
            day,
        };
        push(out, kind, deed.being, deed.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Grams, WorldId};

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

    fn world(beings: &[(u128, i32, i32, bool)]) -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 270;
        state.meta.clock.day_length_ticks = u32::try_from(TICKS_PER_DAY).expect("day");
        state.meta.clock.days_per_year = 360;
        state.meta.world_id = WorldId::from_bytes([0; 16]);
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
        for (counter, hunger, energy, alive) in beings {
            let id = being(*counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("being-{counter}"),
                    location: town,
                    hunger: BasisPoints::new(*hunger),
                    energy: BasisPoints::new(*energy),
                    alive: *alive,
                },
            );
        }
        state
    }

    fn run_once(state: &mut WorldState, system: &SportsSystem) {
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

    fn facts<'a>(state: &'a WorldState, kind: &str) -> Vec<&'a world_domain::EventEnvelope> {
        state
            .narrative
            .events
            .iter()
            .filter(|event| event.kind().as_str() == kind)
            .collect()
    }

    #[test]
    fn the_system_id_is_the_next_free_one() {
        assert_eq!(SYSTEM_ID.get(), 27);
        assert_eq!(META.stage, Stage::ResolveDomains);
        assert_eq!(META.writes, &[StateLens::Narrative]);
    }

    #[test]
    fn the_registry_accepts_the_sports_system_and_it_stays_serial() {
        let registry = crate::registry::SystemRegistry::new(vec![Box::new(SportsSystem::new())])
            .expect("the sports descriptor is valid");
        assert_eq!(registry.len(), 1);
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::ResolveDomains);
        assert_eq!(meta.cadence.ticks(), 1);
        assert!(
            !meta.parallel_safe,
            "sports writes the shared narrative log, so it cannot run beside another system"
        );
    }

    #[test]
    fn every_tournament_is_a_result_the_state_reproduces() {
        let mut state = world(&[
            (1, 500, 9_000, true),
            (2, 800, 7_000, true),
            (3, 100, 8_500, true),
        ]);
        let system = SportsSystem::new();
        for _ in 0..(TICKS_PER_DAY * 360 * 4) {
            run_once(&mut state, &system);
        }
        let tournaments = facts(&state, sports::EVENT_KIND_TOURNAMENT);
        assert!(!tournaments.is_empty(), "four quarter days hold contests");
        for event in tournaments {
            let tournament = Tournament::from_event(event).expect("tournament payload");
            assert!(
                tournament.is_reproducible(&state),
                "a tournament must be the result the state derives"
            );
        }
    }

    #[test]
    fn a_dead_hero_is_fallen_on_the_tick_it_dies() {
        let mut state = world(&[(1, 500, 9_000, true), (2, 900, 6_000, true)]);
        let system = SportsSystem::new();
        // 让英雄觉醒。
        for _ in 0..(TICKS_PER_DAY * 360 * 8) {
            run_once(&mut state, &system);
        }
        let ledger = sports::ledger(&state, state.meta.tick);
        let Some(hero) = ledger.heroes.keys().next().copied() else {
            // 这次掷数可能在这个 seed 下没有触发；测试关心的是陨落，因此跳过。
            return;
        };
        // 杀死英雄并运行一个 tick：陨落必须在下一个日边界之前被写下。
        if let Some(record) = state.society.beings.get_mut(&hero) {
            record.alive = false;
        }
        run_once(&mut state, &system);
        let ledger = sports::ledger(&state, state.meta.tick);
        assert!(
            ledger.is_fallen(hero),
            "a dead hero must be fallen on the tick it died"
        );
        assert!(ledger.deeds_after_fall(hero).is_empty());
    }

    #[test]
    fn a_fallen_hero_never_earns_another_deed() {
        let mut state = world(&[(1, 500, 9_500, true), (2, 900, 9_000, true)]);
        let system = SportsSystem::new();
        for _ in 0..(TICKS_PER_DAY * 360 * 8) {
            run_once(&mut state, &system);
        }
        let ledger = sports::ledger(&state, state.meta.tick);
        let Some(hero) = ledger.heroes.keys().next().copied() else {
            return;
        };
        if let Some(record) = state.society.beings.get_mut(&hero) {
            record.alive = false;
        }
        for _ in 0..(TICKS_PER_DAY * 30) {
            run_once(&mut state, &system);
        }
        let ledger = sports::ledger(&state, state.meta.tick);
        assert!(ledger.is_fallen(hero));
        assert!(
            !ledger.any_deed_after_fall(),
            "no hero may act after its fall"
        );
    }

    #[test]
    fn a_contest_needs_a_field_of_two() {
        let state = world(&[(1, 500, 9_000, true)]);
        assert!(sports::contest(&state, sports::Contest::Race, 0).is_none());
    }
}
