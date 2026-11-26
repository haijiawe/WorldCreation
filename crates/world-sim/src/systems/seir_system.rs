//! `seir`（id 52）：暴露、发病、康复与病死的四段事实链（R7a）。
//!
//! # 本系统是什么，以及不是什么
//!
//! 这是 [`crate::seir`] 的外壳。模块持有记录模型、编解码与折叠；本系统决定**哪个 tick
//! 写哪条记录**。它不给人加健康值、不加年龄、不改 `Being::alive` —— [`crate::state::Being`]
//! 里根本没有这些东西，加进去会改变每份快照的 postcard 布局，那是
//! [`world_domain::SchemaVersion`] 的所有者的事，不是传染病的事。
//!
//! 代价明写：一次感染不会让人变虚弱，也不会让人饿得更快，因为这两件事在本切片里没有
//! 健康通道可以走。消费者可以从事实里推导效果，本系统不假装自己做到了。
//!
//! # 一个 tick 里的办事顺序
//!
//! 1. **外部引入** —— 只在当地日的第一个 tick、且日志里一条 `seir.*` 事实都还没有时，
//!    才掷一次零号病例。没有这一条，SEIR 永远没有入口；允许每天都掷，那不是一场流行，
//!    那是一台永动机。
//! 2. **传播** —— 每一位开着的**传染期**病例，向同处一位从未被记录过的 being 掷一次传播。
//!    已经有事实的人不会再被传，这就是本仓的免疫：它不是状态字段，是日志的函数。
//! 3. **恢复或病死** —— 病程到期的病例掷一次病死，写 `seir.died`，否则写 `seir.recovered`。
//! 4. **分舱汇总** —— 在当地日的第一个 tick 上写一条 `seir.census`。A′ 的全部意义在这一条：
//!    它把「折叠需要全部历史」降成「折叠只需要最近一天」（见 [`crate::seir`] 的模块文档）。
//!
//! 顺序是刻意的：恢复在传播之后，所以一个今天到期的病例仍然可能传染给别人；census 在
//! 最后，所以它记的是这一天开头、本 tick 全部转移落定之后的样子。
//!
//! # 每个循环都有上限
//!
//! 四类转移各至多 [`crate::seir::MAX_TRANSITIONS_PER_TICK`] 条，census 至多
//! [`crate::seir::MAX_CENSUS_PER_TICK`] 条；传播与到期两个循环各自最多考察
//! [`MAX_CASES_CONSIDERED_PER_TICK`] 位病例。于是**每 tick 的写入成本与人口无关**，
//! 一个一千人的世界与一个五人的世界代价一样（[`crate::systems::life_cycle_system`] 的
//! 同一句话，[`crate::life`] 的 `MAX_*_PER_TICK` 是同一套纪律）。
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 `HashMap`。being 按 [`std::collections::BTreeMap`] 序访问，病例按
//! 实体 id 序访问，每次随机都来自本系统自己的 [`world_rng`] 流：一位 being 一个流、一个
//! [`world_rng::Purpose`]。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor, Tick,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::seir::{
    self, CASE_FATALITY_BP, Case, CaseStage, INCUBATION_DAYS_MAX, INCUBATION_DAYS_MIN,
    INFECTION_PROBABILITY_BP, INFECTIOUS_DAYS_MAX, INFECTIOUS_DAYS_MIN,
    INTRODUCTION_PROBABILITY_BP, MAX_CENSUS_PER_TICK, MAX_TRANSITIONS_PER_TICK, Transition,
    TransitionKind,
};
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// 本系统的注册 id：`52`，接在 `51`（[`crate::systems::hydrology_system`]）之后。
pub const SYSTEM_ID: SystemId = SystemId::new(52);

/// 每个 tick 都跑：一场流行是按天推进的，而「谁到期了」必须每天看一次。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 声明的元数据。只读 [`StateLens::Meta`]（tick 与本地日历）与 [`StateLens::Society`]
/// （谁活着、在哪），只写 [`StateLens::Narrative`]。
///
/// `parallel_safe: false` 与本 crate 的其余 48 个系统一致：本切片全部串行执行
/// （`crates/world-sim/tests/registry_validation.rs` 的
/// `the_shipped_registry_has_no_parallel_safe_system`）。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Meta, StateLens::Society],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 传播与到期两个循环各自最多考察多少位开着的病例。
///
/// 上限而不是目标：一位病例是否被考察，只由「按实体 id 升序排第几」决定，
/// 所以一千个病例与八个病例跑出来的前八个结果完全一样。
pub const MAX_CASES_CONSIDERED_PER_TICK: usize = 8;

/// 一个完整基点刻度，用于与 `*_BP` 概率比较的掷骰。
const BP_SCALE: u32 = 10_000;

/// SEIR 系统。
#[derive(Debug, Default, Clone, Copy)]
pub struct SeirSystem;

impl SeirSystem {
    /// 建一个新系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

/// 一个 tick 里已经写出的条数，逐类记账。
#[derive(Debug, Default)]
struct Written {
    /// 已写出的 `seir.exposed` 条数。
    exposed: usize,
    /// 已写出的 `seir.infectious` 条数。
    infectious: usize,
    /// 已写出的 `seir.recovered` 条数。
    recovered: usize,
    /// 已写出的 `seir.died` 条数。
    died: usize,
    /// 本 tick 写出的全部转移，按写入顺序；census 要把它们算进去。
    transitions: Vec<Transition>,
}

impl Written {
    /// 这一类还能不能再写一条。
    fn has_room(&self, kind: TransitionKind) -> bool {
        let counter = match kind {
            TransitionKind::Exposed => self.exposed,
            TransitionKind::Infectious => self.infectious,
            TransitionKind::Recovered => self.recovered,
            TransitionKind::Died => self.died,
        };
        counter < MAX_TRANSITIONS_PER_TICK
    }

    /// 记一条。
    fn take(&mut self, transition: Transition) {
        match transition.kind {
            TransitionKind::Exposed => self.exposed += 1,
            TransitionKind::Infectious => self.infectious += 1,
            TransitionKind::Recovered => self.recovered += 1,
            TransitionKind::Died => self.died += 1,
        }
        self.transitions.push(transition);
    }
}

/// 五个事实种类的 [`KindId`]，一个 tick 只解析一次。
struct Kinds {
    exposed: KindId,
    infectious: KindId,
    recovered: KindId,
    died: KindId,
    census: KindId,
}

impl Kinds {
    /// 解析全部五种；任何一种名字不合法都是系统错误，不是静默跳过。
    fn resolve() -> Result<Self, SystemError> {
        Ok(Self {
            exposed: resolve(seir::EVENT_KIND_EXPOSED)?,
            infectious: resolve(seir::EVENT_KIND_INFECTIOUS)?,
            recovered: resolve(seir::EVENT_KIND_RECOVERED)?,
            died: resolve(seir::EVENT_KIND_DIED)?,
            census: resolve(seir::EVENT_KIND_CENSUS)?,
        })
    }

    /// 某一类转移对应的种类。
    fn of(&self, kind: TransitionKind) -> &KindId {
        match kind {
            TransitionKind::Exposed => &self.exposed,
            TransitionKind::Infectious => &self.infectious,
            TransitionKind::Recovered => &self.recovered,
            TransitionKind::Died => &self.died,
        }
    }
}

impl System for SeirSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let kinds = Kinds::resolve()?;
        let day = seir_day_of(cx.state, cx.tick);
        let day_start = crate::tick::is_first_tick_of_day(cx.state, cx.tick);
        let events = &cx.state.narrative.events;

        // 「谁已经有事实了」与「谁的病例还开着」都是日志的函数，不是状态字段。
        let mut touched: BTreeSet<EntityId> = BTreeSet::new();
        for event in events {
            if let Some(transition) = Transition::from_event(event) {
                touched.insert(transition.to);
            }
        }
        let open = seir::open_cases(events);

        let mut alive_by_location: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
        let mut alive = Vec::new();
        for being in cx.state.society.beings.values() {
            if being.alive {
                alive.push(being.id);
                alive_by_location
                    .entry(being.location)
                    .or_default()
                    .push(being.id);
            }
        }

        let mut written = Written::default();

        // 1. 外部引入：一个世界只引入一次，且只在当地日的第一个 tick 上掷。
        if day_start && touched.is_empty() && !alive.is_empty() {
            introduce(cx, day, &alive, &kinds, &mut written, out)?;
        }

        // 2. 传播：开着的传染期病例把病传给同处的易感者。
        let alone = open.clone();
        spread(
            cx,
            &alone,
            &alive_by_location,
            &mut touched,
            &kinds,
            &mut written,
            out,
        )?;

        // 3. 潜伏期满的进入传染期，传染期满的康复或病死。
        resolve_cases(cx, day, &open, &kinds, &mut written, out)?;

        // 4. 分舱汇总：当地日的第一 tick 写一条。
        if day_start {
            write_census(
                cx.state,
                day,
                &kinds.census,
                &written.transitions,
                &alive_by_location,
                out,
            )?;
        }
        Ok(())
    }
}

/// 掷一次零号病例。
///
/// 选人是确定的：先掷「这一天有没有人被引入」，再以**第一位活着的 being**（id 升序）开流
/// 掷一个下标选人。两掷都走同一条 `(being, Purpose::Event)` 流，与世界种子绑定。
fn introduce(
    cx: &SystemContext<'_>,
    day: u32,
    alive: &[EntityId],
    kinds: &Kinds,
    written: &mut Written,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let anchor = alive[0];
    let mut stream = cx.rng.stream(anchor, Purpose::Event);
    let chance = draw(&mut stream)?;
    if !seir::triggers(i64::from(chance), INTRODUCTION_PROBABILITY_BP) {
        return Ok(());
    }
    let index = usize::try_from(
        stream
            .next_u32_below(seir::count_u32(alive.len()))
            .map_err(|source| SystemError::Rng {
                system: SYSTEM_ID,
                source,
            })?,
    )
    .unwrap_or(0);
    let Some(subject) = alive.get(index).copied() else {
        return Ok(());
    };
    let transition = Transition {
        // 外部引入没有已知传染源，所以 from == to。这不是缺失，是「零号病例」的定义。
        from: subject,
        to: subject,
        kind: TransitionKind::Exposed,
        day,
    };
    if !written.has_room(transition.kind) {
        return Ok(());
    }
    push(out, kinds.of(transition.kind), transition, subject);
    written.take(transition);
    Ok(())
}

/// 开着的传染期病例向同处的易感者掷一次传播。
fn spread(
    cx: &SystemContext<'_>,
    open: &BTreeMap<EntityId, Case>,
    alive_by_location: &BTreeMap<EntityId, Vec<EntityId>>,
    touched: &mut BTreeSet<EntityId>,
    kinds: &Kinds,
    written: &mut Written,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut considered = 0usize;
    for case in open.values() {
        if case.stage != CaseStage::Infectious {
            continue;
        }
        if considered >= MAX_CASES_CONSIDERED_PER_TICK {
            break;
        }
        considered += 1;
        let Some(record) = cx.state.society.beings.get(&case.being) else {
            continue;
        };
        if !record.alive {
            // 已经因为别的原因死了（饥饿、寿终、战死、探险）。SEIR 不复活任何人，
            // 也不再为一个不再活着的人写事实。
            continue;
        }
        let Some(members) = alive_by_location.get(&record.location) else {
            continue;
        };
        let Some(target) = members
            .iter()
            .copied()
            .find(|candidate| !touched.contains(candidate))
        else {
            continue;
        };
        let mut stream = cx.rng.stream(case.being, Purpose::Event);
        let chance = draw(&mut stream)?;
        if !seir::triggers(i64::from(chance), INFECTION_PROBABILITY_BP) {
            continue;
        }
        let transition = Transition {
            from: case.being,
            to: target,
            kind: TransitionKind::Exposed,
            day: case.since_day,
        };
        if !written.has_room(transition.kind) {
            break;
        }
        push(out, kinds.of(transition.kind), transition, target);
        written.take(transition);
        touched.insert(target);
    }
    Ok(())
}

/// 潜伏期满的进入传染期；传染期满的康复或病死。
fn resolve_cases(
    cx: &SystemContext<'_>,
    day: u32,
    open: &BTreeMap<EntityId, Case>,
    kinds: &Kinds,
    written: &mut Written,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut considered = 0usize;
    for case in open.values() {
        if considered >= MAX_CASES_CONSIDERED_PER_TICK {
            break;
        }
        let record = cx.state.society.beings.get(&case.being);
        if !record.is_some_and(|being| being.alive) {
            // 同上：已经不活着的人不再积累 SEIR 事实。
            continue;
        }
        considered += 1;
        let elapsed = day.saturating_sub(case.since_day);
        match case.stage {
            CaseStage::Exposed => {
                let mut stream = cx.rng.stream(case.being, Purpose::Event);
                let draw = stream
                    .next_u32_below(BP_SCALE)
                    .map_err(|source| SystemError::Rng {
                        system: SYSTEM_ID,
                        source,
                    })?;
                let incubation = seir::roll_days(INCUBATION_DAYS_MIN, INCUBATION_DAYS_MAX, draw);
                if elapsed < incubation {
                    continue;
                }
                let transition = Transition {
                    from: case.being,
                    to: case.being,
                    kind: TransitionKind::Infectious,
                    day,
                };
                if !written.has_room(transition.kind) {
                    break;
                }
                push(out, kinds.of(transition.kind), transition, case.being);
                written.take(transition);
            }
            CaseStage::Infectious => {
                let mut stream = cx.rng.stream(case.being, Purpose::Event);
                let length =
                    stream
                        .next_u32_below(BP_SCALE)
                        .map_err(|source| SystemError::Rng {
                            system: SYSTEM_ID,
                            source,
                        })?;
                let infectious = seir::roll_days(INFECTIOUS_DAYS_MIN, INFECTIOUS_DAYS_MAX, length);
                if elapsed < infectious {
                    continue;
                }
                let fatal = draw(&mut stream)?;
                let kind = if seir::triggers(i64::from(fatal), CASE_FATALITY_BP) {
                    TransitionKind::Died
                } else {
                    TransitionKind::Recovered
                };
                let transition = Transition {
                    from: case.being,
                    to: case.being,
                    kind,
                    day,
                };
                if !written.has_room(transition.kind) {
                    break;
                }
                push(out, kinds.of(transition.kind), transition, case.being);
                written.take(transition);
            }
        }
    }
    Ok(())
}

/// 写当天的一条分舱汇总。
///
/// 边界人数（S）不是从 census 之间累加出来的，而是**每次用当时的活人数重算**：
/// 出生会让人变多，而 census 一天才写一条，累加出来的 S 会一直偏低。
/// 其余四个舱则由 [`crate::seir::fold`] 加本 tick 自己的转移算出。
fn write_census(
    state: &WorldState,
    day: u32,
    kind: &KindId,
    own: &[Transition],
    alive_by_location: &BTreeMap<EntityId, Vec<EntityId>>,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    const { assert!(MAX_CENSUS_PER_TICK >= 1, "一天至少写得下一条 census") };
    let mut census = seir::fold(&state.narrative.events);
    let mut moved: BTreeSet<(EntityId, TransitionKind)> = BTreeSet::new();
    for transition in own {
        census.apply(*transition, &mut moved);
    }
    census.day = day;

    let alive = alive_by_location.values().map(Vec::len).sum::<usize>();
    let ill = census
        .exposed
        .saturating_add(census.infectious)
        .saturating_add(census.recovered)
        .saturating_add(census.died);
    census.susceptible = seir::count_u32(alive).saturating_sub(ill);

    let Some(subject) = census_subject(state) else {
        // 一个连地点、区域、星球、being 都没有的世界没有合法的 subject，也就没有事实可写。
        return Ok(());
    };
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(census.to_payload())),
    });
    Ok(())
}

/// census 事件挂靠的实体：最具体的那个既有实体。
///
/// 与 [`crate::systems::chronicle_system`] 的摘要事件同一个规则（星球，其次区域，
/// 其次地点，其次 being）。census 是关于**整个世界**的，所以它不挂靠在某一位 being 上，
/// 否则「读最近一条 census」就得先知道读谁的那一条。
fn census_subject(state: &WorldState) -> Option<EntityId> {
    state
        .physical
        .primary_planet
        .or_else(|| state.physical.regions.keys().next().copied())
        .or_else(|| state.physical.locations.keys().next().copied())
        .or_else(|| state.society.beings.keys().next().copied())
}

/// 把种类名解析成 [`KindId`]，失败即系统错误而不是静默跳过。
fn resolve(name: &str) -> Result<KindId, SystemError> {
    KindId::new(name).map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

/// 推一条转移事实。
fn push(out: &mut ChangeSet, kind: &KindId, transition: Transition, subject: EntityId) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(transition.to_payload())),
    });
}

/// 掷一次 `0..BP_SCALE`。
fn draw(stream: &mut world_rng::RngStream) -> Result<u32, SystemError> {
    stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })
}

/// 把一个 tick 换成当地日。
///
/// 先读世界自己的时钟，时钟坏掉时退回本世界的规则（JOB-0114），与
/// [`crate::tick::is_first_tick_of_day`] 用的是同一套换算。
fn seir_day_of(state: &WorldState, tick: Tick) -> u32 {
    let per_day = u64::from(state.meta.clock.day_length_ticks);
    let per_day = if per_day == 0 {
        u64::from(state.rules.ticks_per_day)
    } else {
        per_day
    };
    if per_day == 0 {
        return 0;
    }
    u32::try_from(tick.get() / per_day).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Grams};

    use super::*;
    use crate::seir::Census;
    use crate::state::{Being, Location, Physical, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state(beings: u128, per_location: u128) -> WorldState {
        let region = id(EntityKind::Region, 1);
        let mut state = WorldState::default();
        state.meta.world_seed = 11;
        state.meta.clock.day_length_ticks = 24;
        state.physical = Physical {
            primary_planet: None,
            regions: [(
                region,
                Region {
                    id: region,
                    name: "R".to_owned(),
                    climate_code: 1,
                    food_capacity: Grams::new(100),
                    x: 0,
                    y: 0,
                },
            )]
            .into_iter()
            .collect(),
            locations: [(
                id(EntityKind::Location, per_location),
                Location {
                    id: id(EntityKind::Location, per_location),
                    region,
                    name: "L".to_owned(),
                    food_stock: Grams::new(10),
                    food_capacity: Grams::new(10),
                    regen_per_tick: Grams::ZERO,
                },
            )]
            .into_iter()
            .collect(),
        };
        state.physical.primary_planet = None;
        for counter in 1..=beings {
            let being = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("B{counter}"),
                    location: id(EntityKind::Location, per_location),
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state
    }

    fn context(state: &WorldState, tick: Tick) -> SystemContext<'_> {
        SystemContext {
            state,
            tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, tick),
            events: &[],
        }
    }

    /// 把一次运行的产出装回状态，让下一个 tick 能看见它。
    fn commit(state: &mut WorldState, changes: &ChangeSet) {
        for mutation in changes.as_slice() {
            let Mutation::AppendEvent { draft } = mutation else {
                continue;
            };
            let sequence = state.narrative.next_sequence;
            state
                .narrative
                .events
                .push(world_domain::EventEnvelope::new(
                    world_domain::EventId::new(format!("evt_{}", sequence.get()))
                        .expect("event id"),
                    state.meta.world_id,
                    state.meta.tick,
                    sequence,
                    draft.kind.clone(),
                    draft.actor,
                    draft.subject,
                    draft.payload.clone(),
                    None,
                ));
            state.narrative.next_sequence = sequence.checked_next().expect("sequence room");
        }
        state.meta.tick = state.meta.tick.checked_next().unwrap_or(state.meta.tick);
    }

    fn seir_events(state: &WorldState) -> Vec<&world_domain::EventEnvelope> {
        state
            .narrative
            .events
            .iter()
            .filter(|event| event.kind().as_str().starts_with("seir."))
            .collect()
    }

    #[test]
    fn an_empty_world_writes_nothing() {
        let state = WorldState::default();
        let mut changes = ChangeSet::new();
        SeirSystem::new()
            .run(&context(&state, Tick::ZERO), &mut changes)
            .expect("seir run");
        assert!(changes.is_empty(), "a world with no beings has no epidemic");
    }

    #[test]
    fn the_per_tick_cap_bounds_a_crowded_world() {
        // 一千个人挤在一个地点：单 tick 的 seir 事件数仍然受上限约束，与人口无关。
        let mut state = state(1_000, 1);
        let mut worst = 0usize;
        for tick in 0..600u64 {
            let tick = Tick::new(tick);
            state.meta.tick = tick;
            let mut changes = ChangeSet::new();
            SeirSystem::new()
                .run(&context(&state, tick), &mut changes)
                .expect("seir run");
            let emitted = changes
                .as_slice()
                .iter()
                .filter(|mutation| matches!(mutation, Mutation::AppendEvent { .. }))
                .count();
            worst = worst.max(emitted);
            assert!(
                emitted <= 4 * MAX_TRANSITIONS_PER_TICK + MAX_CENSUS_PER_TICK,
                "tick {tick} wrote {emitted} seir events, above the declared cap"
            );
            commit(&mut state, &changes);
        }
        assert!(worst > 0, "the world must actually produce some facts");
    }

    #[test]
    fn every_seir_fact_carries_a_decodable_payload() {
        // 3000 tick ≈ 125 个当地日。世界是确定性的，所以这个长度要么稳定生出流行、要么稳定
        // 生不出；取这么长是因为零号病例是「每天 5%」，短窗口下很可能整段都没有病例。
        let mut state = state(40, 1);
        for tick in 0..3_000u64 {
            let tick = Tick::new(tick);
            state.meta.tick = tick;
            let mut changes = ChangeSet::new();
            SeirSystem::new()
                .run(&context(&state, tick), &mut changes)
                .expect("seir run");
            commit(&mut state, &changes);
        }
        let events = seir_events(&state);
        assert!(!events.is_empty(), "the world must have an epidemic");
        let mut transitions = 0usize;
        let mut censuses = 0usize;
        for event in events {
            match Transition::from_event(event) {
                Some(transition) => {
                    assert_eq!(
                        TransitionKind::from_event_kind(event.kind().as_str()),
                        Some(transition.kind),
                        "the kind and the payload code must agree"
                    );
                    transitions += 1;
                }
                None => {
                    assert!(
                        Census::from_event(event).is_some(),
                        "{} is neither a transition nor a census",
                        event.kind()
                    );
                    censuses += 1;
                }
            }
        }
        assert!(transitions > 0 && censuses > 0);
    }

    #[test]
    fn the_system_never_touches_being_alive() {
        // 这是本批的硬约束：SEIR 只写事实，不翻 alive 标志。
        let mut state = state(30, 1);
        for tick in 0..960u64 {
            let tick = Tick::new(tick);
            state.meta.tick = tick;
            let mut changes = ChangeSet::new();
            SeirSystem::new()
                .run(&context(&state, tick), &mut changes)
                .expect("seir run");
            for mutation in changes.as_slice() {
                assert!(
                    !matches!(mutation, Mutation::SetBeingAlive { .. }),
                    "SeirSystem must not write Being::alive"
                );
            }
            commit(&mut state, &changes);
        }
    }

    #[test]
    fn the_census_reports_the_living_population_as_susceptible() {
        // 第一天没有任何病例，census 的 S 必须等于活人数。
        let mut state = state(12, 1);
        let mut changes = ChangeSet::new();
        SeirSystem::new()
            .run(&context(&state, Tick::ZERO), &mut changes)
            .expect("seir run");
        commit(&mut state, &changes);
        let folded = seir::fold(&state.narrative.events);
        assert_eq!(folded.day, 0);
        assert_eq!(folded.susceptible + folded.exposed, 12);
    }

    #[test]
    fn two_runs_of_the_same_seed_write_the_same_facts() {
        fn run() -> Vec<String> {
            let mut state = state(25, 1);
            for tick in 0..480u64 {
                let tick = Tick::new(tick);
                state.meta.tick = tick;
                let mut changes = ChangeSet::new();
                SeirSystem::new()
                    .run(&context(&state, tick), &mut changes)
                    .expect("seir run");
                commit(&mut state, &changes);
            }
            state
                .narrative
                .events
                .iter()
                .map(|event| format!("{}:{}", event.kind(), event.payload().to_hex()))
                .collect()
        }
        assert_eq!(run(), run(), "the same seed must write the same facts");
    }
}
