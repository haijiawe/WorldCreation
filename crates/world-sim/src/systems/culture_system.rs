//! `culture`（id 24）：作品、引用、建筑、节庆与演出。
//!
//! # 本系统是什么，以及不是什么
//!
//! 这是 [`crate::culture`] 的外壳。该模块拥有记录模型、两个生命
//! 周期和规则；本系统决定某个 tick 写下*哪条*记录。
//!
//! 它不给定居点一个文化分数，也不给建筑一个队列。[`crate::state::Location`]
//! 只有食物与容量，别无其他，而 [`crate::state::Being`] 没有创造力、
//! 智识或年龄。因此移植版从状态确实拥有的内容导出输入 ——
//! `food_capacity` 代替一个地方的大小，`food_stock / food_capacity` 代替
//! 它的盈余 —— 其余一切记录为事实。
//!
//! # 两个生命周期
//!
//! 一件**作品**被创作、传播、衰减并退役。它的传播度是*派生*的，绝不回写：
//! [`crate::culture::spread_at`] 从创作时记录的传播度中减去年度衰减，
//! 因此日志对每件作品只留一行，而衰减是年龄的函数。这就是
//! makes "作品生命周期" auditable without a mutable counter.
//!
//! 一条**引用**只能指向标识符*严格更小*、且在引用时刻仍然
//! 存活的著作。由于标识符来自作品诞生的日期，
//! 引用图在构造上就是无环的 —— 无法写出环，即使
//! 本系统有 bug 也不行，因为 [`crate::culture::Reference::is_legal`] 会拒绝它。
//!
//! 一座**建筑**沿 `Planned → Building → Done → Derelict` 移动。四条合法边在
//! [`crate::culture::building_transition`] 中，本系统在每次写入前都会询问
//! 该函数。建筑的等级只升不降，并且在壳完工时上升。
//!
//! # 一个 tick 内的办事顺序
//!
//! 1. **节庆** —— 四个季度日，每 tick至多一次，每年每种至多一次。
//! 2. **作品** —— 本地方年尚未创作过的 being 可以掷骰一次。
//! 3. **引用** —— 本 tick 诞生的作品可以引用一件更早的存活作品。
//! 4. **退役** —— 派生传播度已归零的作品被退役。
//! 5. **建筑** —— 有盈余的地方可以规划一座，且规划可以推进。
//! 6. **演出** —— 一件存活作品可以被演出。
//!
//! 节庆排在最先，使节庆日的演出可以是更盛大的那场；引用
//! 排在工作之后，使引用能够点名同一 tick 创作的作品。
//!
//! # 确定性
//!
//! 没有时钟、没有浮点、没有 `HashMap`。being 与地点按
//! [`std::collections::BTreeMap`] 顺序访问，作品与建筑按标识符升序，
//! 唯一的随机性来自本系统自己的 [`world_rng`] 流，按 being 或按地点分键。
//! 每个循环都有上限。

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::culture::{
    self, Building, BuildingPhase, BuildingState, CultureLedger, Festival, Performance, Reference,
    Work, WorkDomain, WorkRetired,
};
use crate::error::SystemError;
use crate::system::{System, SystemContext};

/// culture 系统的注册 id。
pub const SYSTEM_ID: SystemId = SystemId::new(24);

/// 审视文化的频率：每个 tick，使节庆落在它自己那一天。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 已声明的元数据，与 `docs/05-domain-runtime-contracts.md` 保持同步。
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

/// 节庆之后它的余晖还能提升创作多少本地日。
pub const FESTIVAL_GLOW_DAYS: u32 = 30;

/// 一个本地年内多少场节庆便称得上黄金之年。
pub const GOLDEN_YEAR_FESTIVALS: usize = 2;

/// 库存处于或低于这么多克的地方，在建造上算作繁荣城镇。
pub const BOOM_SURPLUS_BP: i64 = 7_000;

/// 一个建造季持续多少本地日，与旧引擎的九十天一致。
pub const BUILD_SEASON_DAYS: u32 = 90;

/// culture 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct CultureSystem;

impl CultureSystem {
    /// 一个新的 culture 系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for CultureSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let work_kind = resolve(culture::work_kind())?;
        let work_retired_kind = resolve(culture::work_retired_kind())?;
        let reference_kind = resolve(culture::reference_kind())?;
        let building_kind = resolve(culture::building_kind())?;
        let building_state_kind = resolve(culture::building_state_kind())?;
        let festival_kind = resolve(culture::festival_kind())?;
        let performance_kind = resolve(culture::performance_kind())?;

        let day = culture::day_of(cx.state, now);
        let year = culture::year_of(cx.state, now);
        let days_per_year = u32::try_from(culture::days_per_year(cx.state)).unwrap_or(u32::MAX);
        let ledger = culture::ledger(cx.state, now);

        // 本模块每条规则都按本地年或本地季节引用，因此整个
        // 系统在本地日的第一 tick 工作，其余二十三个 tick
        // 不动。没有这道门禁，每年 12% 的概率会每 tick 掷一次，而
        // 季节边界会为其第一天的每个 tick 触发。
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        write_festivals(cx, &ledger, now, day, &festival_kind, out);

        let written = write_works(cx, &ledger, now, day, year, &work_kind, out)?;

        write_citations(&ledger, day, &written, &reference_kind, out);

        write_retirements(&ledger, days_per_year, day, &work_retired_kind, out);

        write_buildings(
            cx,
            &ledger,
            now,
            day,
            &building_kind,
            &building_state_kind,
            out,
        )?;

        write_performances(cx, &ledger, now, day, &performance_kind, out)?;

        Ok(())
    }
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

/// 写入落在这一天上的节庆（如果有）。
fn write_festivals(
    cx: &SystemContext<'_>,
    ledger: &CultureLedger,
    now: world_domain::Tick,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    if culture::MAX_FESTIVALS_PER_TICK == 0 {
        return;
    }
    // 节庆需要地方与人群。没有地点就没人参加，
    // 该事实也没有实体可挂靠。
    let Some(subject) = cx.state.physical.locations.keys().next().copied() else {
        return;
    };
    let Some((year_of_festival, index)) = culture::festival_due(cx.state, ledger, now) else {
        return;
    };
    let mut attendance: u16 = 0;
    for place in cx.state.physical.locations.keys() {
        attendance = attendance.saturating_add(culture::attendance_at(cx.state, *place));
    }
    let festival = Festival {
        festival_id: culture::festival_id_for(year_of_festival, index),
        index,
        year: year_of_festival,
        attendance,
        day,
    };
    // 节庆属于整个世界而非某个地方：它登记在最低
    // 地点之下，使主体保持稳定。
    push(out, kind, subject, festival.to_payload());
}

/// 让本年尚未创作任何东西的 being 为作品掷骰。
///
/// 创作者**每个本地年至多掷一次**，在其自身身份给定的年中之日，而非
/// 每个 tick。每 tick 掷骰会把旧引擎每年 12% 的概率
/// 变成一天之内的必然；年中之日的门禁保住了规则的含义，也让
/// 掷骰保持确定性，而无需第二份状态来记住失败的掷骰。
///
/// 返回的作品就是本 tick 写下的那些，因此引用可以点名它们。
fn write_works(
    cx: &SystemContext<'_>,
    ledger: &CultureLedger,
    now: world_domain::Tick,
    day: u32,
    year: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<Vec<Work>, SystemError> {
    let mut written: Vec<Work> = Vec::new();
    let days_per_year = u32::try_from(culture::days_per_year(cx.state)).unwrap_or(0);
    if days_per_year == 0 {
        return Ok(written);
    }
    let day_of_year = culture::day_of_year(cx.state, now);
    let festivals = ledger.festivals_in(year);
    let golden_year = festivals.len() >= GOLDEN_YEAR_FESTIVALS;
    let glowing = festivals
        .iter()
        .any(|festival| day.saturating_sub(festival.day) <= FESTIVAL_GLOW_DAYS);

    for (author, location) in culture::creator_candidates(cx.state, ledger, year) {
        if written.len() >= culture::MAX_WORKS_PER_TICK {
            break;
        }
        let roll_day = (author.raw() as u32) % days_per_year;
        if day_of_year != roll_day {
            continue;
        }
        let capacity = cx
            .state
            .physical
            .locations
            .get(&location)
            .map_or(0, |place| place.food_capacity.get().max(0));
        let atmosphere = culture::atmosphere_of(cx.state, location);
        let chance = culture::create_chance_bp(golden_year, glowing, atmosphere);
        let mut stream = cx.rng.stream(author, Purpose::Culture);
        let roll = draw(&mut stream)?;
        // 旧引擎的 `shouldCreate` 是*含*比较，与其
        // `shouldTrigger` 不同；那种不对称在那边是有意的，这里予以保留。
        if i64::from(roll) > chance {
            continue;
        }
        let masterpiece_roll = draw(&mut stream)?;
        let spread_roll = draw(&mut stream)?;
        let masterpiece = i64::from(masterpiece_roll) < culture::MASTERPIECE_BP;
        let quality = culture::roll_quality(masterpiece, masterpiece_roll);
        let work = Work {
            work_id: culture::work_id_for(day, author),
            author,
            domain: WorkDomain::of_place(capacity),
            quality,
            spread: culture::initial_spread(quality, spread_roll),
            day,
        };
        push(out, kind, author, work.to_payload());
        written.push(work);
    }
    Ok(written)
}

/// 让本 tick 诞生的作品引用一件更早的存活作品。
fn write_citations(
    ledger: &CultureLedger,
    day: u32,
    born: &[Work],
    kind: &KindId,
    out: &mut ChangeSet,
) {
    let mut written = 0usize;
    for citing in born {
        if written >= culture::MAX_REFERENCES_PER_TICK {
            break;
        }
        let Some(cited_id) = culture::citation_candidates(ledger, citing.work_id)
            .first()
            .copied()
        else {
            continue;
        };
        let reference = Reference {
            work_id: citing.work_id,
            cited_id,
            day,
        };
        // 无环保证就是这道检查，而不是调用方的好意。
        if !reference.is_legal(ledger) {
            continue;
        }
        push(out, kind, citing.author, reference.to_payload());
        written += 1;
    }
}

/// 退役派生传播度已耗尽的那些作品。
fn write_retirements(
    ledger: &CultureLedger,
    days_per_year: u32,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    for work_id in culture::retirement_candidates(ledger, days_per_year, day) {
        let Some(work) = ledger.works.get(&work_id).copied() else {
            continue;
        };
        let retired = WorkRetired { work_id, day };
        push(out, kind, work.author, retired.to_payload());
    }
}

/// 在有盈余处规划一座建筑，并推进到期的规划。
///
/// 两个方向都跑在**季节边界**上，相隔一个九十天的本地季节，这
/// 就是旧引擎建造所用的节奏。在同一边界上奠基与推进
/// 意味着壳用三个季节走完 `Planned → Building → Done`，而壳的标识符
/// （`building_id_for(day, location)`）绝不会冲突，因为一个地方每季
/// 至多奠基一个壳。
fn write_buildings(
    cx: &SystemContext<'_>,
    ledger: &CultureLedger,
    now: world_domain::Tick,
    day: u32,
    kind: &KindId,
    state_kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if !culture::day_of_year(cx.state, now).is_multiple_of(BUILD_SEASON_DAYS) {
        return Ok(());
    }
    let mut states = 0usize;
    let mut founded = 0usize;
    for (location, surplus_bp) in culture::building_candidates(cx.state, ledger) {
        if founded >= culture::MAX_BUILDINGS_PER_TICK
            || states + 2 > culture::MAX_BUILDING_STATES_PER_TICK
        {
            break;
        }
        let boom = surplus_bp >= BOOM_SURPLUS_BP;
        let mut stream = cx.rng.stream(location, Purpose::Economy);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > culture::build_chance_bp(surplus_bp, boom) {
            continue;
        }
        // 地方越高越大：新壳从已完工的最高层之上一级起步，
        // 并受上限约束，因此地方的等级永不下降。
        let tallest = ledger
            .buildings_at(location)
            .iter()
            .map(|building| ledger.level_of(building.building_id))
            .max()
            .unwrap_or(0);
        let level = if tallest == 0 {
            1
        } else if culture::may_upgrade(tallest) {
            tallest.saturating_add(1)
        } else {
            culture::MAX_BUILDING_LEVEL
        };
        let building = Building {
            building_id: culture::building_id_for(day, location),
            location,
            level,
            day,
        };
        push(out, kind, location, building.to_payload());
        let planned = BuildingState {
            building_id: building.building_id,
            phase: BuildingPhase::Planned,
            level,
            day,
        };
        push(out, state_kind, location, planned.to_payload());
        founded += 1;
        states += 2;
    }

    // 让每个规划沿一条合法边推进，然后让饥饿之地的完工壳陷入
    // 荒废。两个方向都经由该表。
    for (building_id, next) in culture::building_move_candidates(ledger) {
        if states >= culture::MAX_BUILDING_STATES_PER_TICK {
            break;
        }
        let from = ledger.phase_of(building_id);
        if !culture::building_transition(from, next) {
            continue;
        }
        let Some(building) = ledger.buildings.get(&building_id).copied() else {
            continue;
        };
        let finished = next == BuildingPhase::Done;
        let level = if finished && culture::may_upgrade(building.level) {
            building.level.saturating_add(1)
        } else {
            building.level
        };
        let state = BuildingState {
            building_id,
            phase: next,
            level,
            day,
        };
        push(out, state_kind, building.location, state.to_payload());
        states += 1;
    }

    for building in ledger.buildings.values() {
        if states >= culture::MAX_BUILDING_STATES_PER_TICK {
            break;
        }
        if ledger.phase_of(building.building_id) != BuildingPhase::Done {
            continue;
        }
        let Some(place) = cx.state.physical.locations.get(&building.location) else {
            continue;
        };
        if place.food_stock.get() > 0 {
            continue;
        }
        if !culture::building_transition(BuildingPhase::Done, BuildingPhase::Derelict) {
            continue;
        }
        let state = BuildingState {
            building_id: building.building_id,
            phase: BuildingPhase::Derelict,
            level: ledger.level_of(building.building_id),
            day,
        };
        push(out, state_kind, building.location, state.to_payload());
        states += 1;
    }
    Ok(())
}

/// 让一件存活作品被演出。
///
/// 演出是年度场合，不是每 tick 的：掷骰每本地年一次，在
/// 第一天，而节庆落在同一天时，同一天还带有节庆加成。
fn write_performances(
    cx: &SystemContext<'_>,
    ledger: &CultureLedger,
    now: world_domain::Tick,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if culture::day_of_year(cx.state, now) != 0 {
        return Ok(());
    }
    let year = culture::year_of(cx.state, cx.tick);
    let on_a_festival_day = ledger
        .festivals_in(year)
        .iter()
        .any(|festival| festival.day == day);
    let chance = if on_a_festival_day {
        culture::FESTIVAL_PERFORMANCE_BP
    } else {
        culture::PERFORMANCE_BP
    };
    let mut written = 0usize;
    for work in culture::performance_candidates(ledger) {
        if written >= culture::MAX_PERFORMANCES_PER_TICK {
            break;
        }
        let mut stream = cx.rng.stream(work.author, Purpose::Event);
        let roll = draw(&mut stream)?;
        if i64::from(roll) > chance {
            continue;
        }
        let performance = Performance {
            performance_id: culture::performance_id_for(day, work.work_id),
            work_id: work.work_id,
            performer: work.author,
            day,
        };
        push(out, kind, work.author, performance.to_payload());
        written += 1;
    }
    Ok(())
}
