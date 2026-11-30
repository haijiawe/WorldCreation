//! `seir`（id 52）：暴露、发病、康复与病死的四段事实链（R7a，R29 接入免疫、分年龄
//! CFR 与医疗容量）。
//!
//! # 本系统是什么，以及不是什么
//!
//! 这是 [`crate::seir`] 的外壳。模块持有记录模型、编解码与折叠；本系统决定**哪个 tick
//! 写哪条记录**。R29 起，康复会写一条跨日的免疫到期日到 [`crate::state::WorldState::health`]，
//! 暴露会在同一条 change set 里扣一点精力；`Being::alive` 仍不归它写——`seir.died` 是事实，
//! 由 [`crate::systems::aging_system`] 在下一个日界收口。
//!
//! # 一个 tick 里的办事顺序
//!
//! 1. **外部引入** —— 只在当地日的第一个 tick、且当前没有活跃病例时，掷一次 0.5% 的
//!    零号病例。没有这一条，SEIR 永远没有入口；允许每天都掷但没有活跃病例才算，
//!    才不是一台永动机。
//! 2. **传播** —— 每一位开着的**传染期**病例，向同处一位既不在活跃病例、也不在免疫期的
//!    being 掷一次传播。免疫是状态（180 天），不是“感染过就终身免疫”。
//! 3. **恢复或病死** —— 病程到期的病例按年龄 CFR 掷一次病死；当天排在该地点治疗位
//!    前面的病例按 40% CFR 计。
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
    BasisPoints, Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens,
    SystemId, SystemMetaDescriptor, Tick,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::health;
use crate::seir::{
    self, Case, CaseStage, INCUBATION_DAYS_MAX, INCUBATION_DAYS_MIN, INFECTION_PROBABILITY_BP,
    INFECTIOUS_DAYS_MAX, INFECTIOUS_DAYS_MIN, INTRODUCTION_PROBABILITY_BP, MAX_CENSUS_PER_TICK,
    MAX_TRANSITIONS_PER_TICK, Transition, TransitionKind,
};
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// 本系统的注册 id：`52`，接在 `51`（[`crate::systems::hydrology_system`]）之后。
pub const SYSTEM_ID: SystemId = SystemId::new(52);

/// 每个 tick 都跑：一场流行是按天推进的，而「谁到期了」必须每天看一次。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 声明的元数据。只读 [`StateLens::Meta`]（tick 与本地日历）、[`StateLens::Society`]
/// （谁活着、在哪、年龄）与 [`StateLens::Physical`]（地点医疗容量），写
/// [`StateLens::Narrative`]（SEIR 事实）与 [`StateLens::Society`]（免疫表与精力）。
///
/// `parallel_safe: false` 与本 crate 的其余 48 个系统一致：本切片全部串行执行
/// （`crates/world-sim/tests/registry_validation.rs` 的
/// `the_shipped_registry_has_no_parallel_safe_system`）。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Meta, StateLens::Society, StateLens::Physical],
    &[StateLens::Narrative, StateLens::Society],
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
        // “谁还开着”是日志的函数；免疫是状态里的到期日。R29 不再把所有历史转移当免疫。
        let open = seir::open_cases(cx.state.narrative.folded_events());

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

        // 1. 外部引入：当天第一个 tick、当前没有活跃病例时才掷；免疫期里的人不作为零号。
        if day_start && open.is_empty() && !alive.is_empty() {
            introduce(cx, day, &alive, &kinds, &mut written, out)?;
        }

        // 2. 传播：开着的传染期病例把病传给同处、不在活跃病例也不在免疫期的易感者。
        spread(
            cx,
            day,
            &open,
            &alive_by_location,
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
    let eligible: Vec<EntityId> = alive
        .iter()
        .copied()
        .filter(|id| !cx.state.health.is_immune(*id, day))
        .collect();
    let Some(anchor) = eligible.first().copied() else {
        return Ok(());
    };
    let mut stream = cx.rng.stream(anchor, Purpose::Event);
    let chance = draw(&mut stream)?;
    if !seir::triggers(i64::from(chance), INTRODUCTION_PROBABILITY_BP) {
        return Ok(());
    }
    let index = usize::try_from(
        stream
            .next_u32_below(seir::count_u32(eligible.len()))
            .map_err(|source| SystemError::Rng {
                system: SYSTEM_ID,
                source,
            })?,
    )
    .unwrap_or(0);
    let Some(subject) = eligible.get(index).copied() else {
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
    pay_energy_cost(cx, subject, out);
    Ok(())
}

/// 开着的传染期病例向同处的易感者掷一次传播。
///
/// 易感 = 活着、不在 `open`（当前病例）、不在免疫期、且本 tick 还没被另一位病例刚传过。
/// 最后一项用 `claimed` 局部集合，而不是“所有历史转移”：历史转移不再等于免疫。
fn spread(
    cx: &SystemContext<'_>,
    day: u32,
    open: &BTreeMap<EntityId, Case>,
    alive_by_location: &BTreeMap<EntityId, Vec<EntityId>>,
    kinds: &Kinds,
    written: &mut Written,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut claimed: BTreeSet<EntityId> = BTreeSet::new();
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
            .find(|candidate| is_susceptible(cx.state, open, day, &claimed, *candidate))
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
            day,
        };
        if !written.has_room(transition.kind) {
            break;
        }
        push(out, kinds.of(transition.kind), transition, target);
        written.take(transition);
        claimed.insert(target);
        pay_energy_cost(cx, target, out);
    }
    Ok(())
}

/// 潜伏期满的进入传染期；传染期满的按年龄 CFR 康复或病死。
///
/// 治疗位由「地点医疗档位」派生：同地点开着的病例按 being id 升序排，序号小于
/// `treatment_slots(food_capacity)` 的算在治，CFR 按 40% 计。没有医疗档位的地点容量为零。
fn resolve_cases(
    cx: &SystemContext<'_>,
    day: u32,
    open: &BTreeMap<EntityId, Case>,
    kinds: &Kinds,
    written: &mut Written,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let treated = treated_cases(cx.state, open);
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
                let base_cfr =
                    health::case_fatality_bp_for_age(age_years_of(cx.state, case.being, day));
                let cfr = health::case_fatality_bp_with_treatment(
                    base_cfr,
                    treated.contains(&case.being),
                );
                let kind = if seir::triggers(i64::from(fatal), cfr) {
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
                if kind == TransitionKind::Recovered {
                    out.push(Mutation::SetImmunity {
                        id: case.being,
                        until_day: Some(day.saturating_add(health::IMMUNITY_DAYS)),
                    });
                }
            }
        }
    }
    Ok(())
}

/// 一个候选者是否还能被传染：不是当前病例、本 tick 没被刚传过、且不在免疫期。
fn is_susceptible(
    state: &WorldState,
    open: &BTreeMap<EntityId, Case>,
    day: u32,
    claimed: &BTreeSet<EntityId>,
    candidate: EntityId,
) -> bool {
    !open.contains_key(&candidate)
        && !claimed.contains(&candidate)
        && !state.health.is_immune(candidate, day)
}

/// 当天在治的病例：按地点聚、按 being id 排序、取前 `treatment_slots` 位。
fn treated_cases(state: &WorldState, open: &BTreeMap<EntityId, Case>) -> BTreeSet<EntityId> {
    let mut by_location: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
    for case in open.values() {
        let Some(being) = state.society.beings.get(&case.being) else {
            continue;
        };
        if being.alive {
            by_location
                .entry(being.location)
                .or_default()
                .push(case.being);
        }
    }
    let mut treated = BTreeSet::new();
    for (location, mut cases) in by_location {
        cases.sort_unstable();
        let slots = usize::from(
            state
                .physical
                .locations
                .get(&location)
                .map_or(0, |place| health::treatment_slots(place.food_capacity)),
        );
        treated.extend(cases.into_iter().take(slots));
    }
    treated
}

/// 这个人现在多少整岁：出生台账优先，其次既有 `Life`；两者都没有就是未知。
fn age_years_of(state: &WorldState, being: EntityId, day: u32) -> Option<u32> {
    let days_per_year = state.rules.days_per_year.max(1);
    if let Some(record) = state.society.births.get(&being) {
        let age_days = i64::from(day).saturating_sub(record.birth_day).max(0);
        let years = age_days / i64::from(days_per_year);
        return Some(u32::try_from(years).unwrap_or(u32::MAX));
    }
    crate::family::age_years(state, being)
}

/// 暴露时立刻扣 15% 精力，最低为零；同一条 change set 里写。
fn pay_energy_cost(cx: &SystemContext<'_>, being: EntityId, out: &mut ChangeSet) {
    let Some(record) = cx.state.society.beings.get(&being) else {
        return;
    };
    let value = BasisPoints::new(
        record
            .energy
            .get()
            .saturating_sub(health::DISEASE_ENERGY_COST_BP)
            .max(0),
    );
    out.push(Mutation::SetBeingEnergy { id: being, value });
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
    let mut census = seir::fold(state.narrative.folded_events());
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
            celestial: Default::default(),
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
            cities: std::collections::BTreeMap::new(),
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
        let folded = seir::fold(state.narrative.folded_events());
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

    #[test]
    fn immunity_blocks_a_candidate_until_its_expiry_day() {
        let mut state = state(2, 1);
        let a = id(EntityKind::Being, 1);
        let b = id(EntityKind::Being, 2);
        state.health.grant_immunity(b, 10);
        let mut open = BTreeMap::new();
        let claimed = BTreeSet::new();
        assert!(is_susceptible(&state, &open, 9, &claimed, a));
        assert!(!is_susceptible(&state, &open, 9, &claimed, b));
        assert!(is_susceptible(&state, &open, 190, &claimed, b));
        open.insert(
            a,
            Case {
                being: a,
                stage: CaseStage::Exposed,
                since_day: 0,
            },
        );
        assert!(!is_susceptible(&state, &open, 0, &claimed, a));
    }

    #[test]
    fn recovery_writes_an_immunity_deadline() {
        // 一个成年病例在第 10 天到期；CFR 5bp 只有 0.05%，循环种子直到至少一次康复。
        let mut found = false;
        for seed in 1..=16 {
            let mut state = state(1, 1);
            state.meta.world_seed = seed;
            state.meta.tick = Tick::new(24 * 10);
            state.society.lives.insert(
                id(EntityKind::Being, 1),
                crate::aging::Life::new(30 * 365, 90 * 365),
            );
            push_test_transition(&mut state, TransitionKind::Exposed, 0, 1);
            push_test_transition(&mut state, TransitionKind::Infectious, 0, 1);
            let mut changes = ChangeSet::new();
            SeirSystem::new()
                .run(&context(&state, Tick::new(24 * 10)), &mut changes)
                .expect("seir run");
            let has_recovery = changes.as_slice().iter().any(|mutation| {
                matches!(
                    mutation,
                    Mutation::AppendEvent { draft }
                        if draft.kind.as_str() == seir::EVENT_KIND_RECOVERED
                )
            });
            if !has_recovery {
                continue;
            }
            assert!(
                changes.as_slice().iter().any(|mutation| {
                    matches!(
                        mutation,
                        Mutation::SetImmunity { id: being, until_day: Some(190) }
                            if *being == id(EntityKind::Being, 1)
                    )
                }),
                "a recovery must set immunity to day + 180"
            );
            found = true;
            break;
        }
        assert!(found, "at least one seed must produce a recovery");
    }

    #[test]
    fn treatment_slots_take_the_lowest_ids_first() {
        let state = state(3, 1);
        let mut open = BTreeMap::new();
        for counter in 1..=3 {
            let being = id(EntityKind::Being, counter);
            open.insert(
                being,
                Case {
                    being,
                    stage: CaseStage::Infectious,
                    since_day: 0,
                },
            );
        }
        let treated = treated_cases(&state, &open);
        assert_eq!(treated.len(), 1, "test location has one treatment slot");
        assert!(treated.contains(&id(EntityKind::Being, 1)));
        assert!(!treated.contains(&id(EntityKind::Being, 2)));
    }

    #[test]
    fn exposure_costs_energy_without_going_below_zero() {
        let mut state = state(1, 1);
        let being = id(EntityKind::Being, 1);
        let cx = context(&state, Tick::ZERO);
        let mut changes = ChangeSet::new();
        pay_energy_cost(&cx, being, &mut changes);
        let Mutation::SetBeingEnergy { value, .. } = changes.as_slice()[0] else {
            panic!("expected energy mutation");
        };
        assert_eq!(value.get(), 8_500);

        if let Some(record) = state.society.beings.get_mut(&being) {
            record.energy = BasisPoints::new(100);
        }
        let cx = context(&state, Tick::ZERO);
        let mut changes = ChangeSet::new();
        pay_energy_cost(&cx, being, &mut changes);
        let Mutation::SetBeingEnergy { value, .. } = changes.as_slice()[0] else {
            panic!("expected energy mutation");
        };
        assert_eq!(value.get(), 0);
    }

    fn push_test_transition(state: &mut WorldState, kind: TransitionKind, day: u32, counter: u128) {
        let being = id(EntityKind::Being, counter);
        let transition = Transition {
            from: being,
            to: being,
            kind,
            day,
        };
        let sequence = state.narrative.next_sequence;
        state
            .narrative
            .events
            .push(world_domain::EventEnvelope::new(
                world_domain::EventId::new(format!("evt_{}", sequence.get())).expect("event id"),
                state.meta.world_id,
                state.meta.tick,
                sequence,
                KindId::new(kind.event_kind()).expect("kind"),
                EventActor::System(SYSTEM_ID),
                being,
                Payload::new(transition.to_payload()),
                None,
            ));
        state.narrative.next_sequence = sequence.checked_next().expect("sequence room");
    }
}
