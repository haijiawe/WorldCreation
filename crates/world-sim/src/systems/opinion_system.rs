//! `opinion`（id 55）：每个区域的信任、传言与失真（R52）。
//!
//! # 一个世界日做什么
//!
//! 1. 按地点把活人摊到区域上，数出每区的饥饿人口；
//! 2. 扫最近一个世界日的 `being.died`，数出每区近期死亡；
//! 3. 用 [`crate::opinion::next_rumor_bp`] / [`crate::opinion::next_distortion_bp`] /
//!    [`crate::opinion::next_trust_bp`] 算每区的下一天，**三个刻度一次写齐**
//!    （[`Mutation::SetOpinion`]）；
//! 4. 传言越过 7,000 且该区最近一个世界年没记过时，写一条 `information.rumor_surge`
//!    （12 字节：信任 u32、传言 u32、失真 u32）。
//!
//! # 它与 `information` / `customs` / `religion` 的分工
//!
//! `information` 记「谁在第几跳知道了哪条消息」，是从事件折叠出来的**不可变事实**；
//! `customs` / `religion` / `culture` 都是折叠账本。本系统写的是「大家信不信、传成什么样」，
//! 是可持久化的**状态**，所以它进 `WorldState.public_opinion`，而不是再折一遍账。
//!
//! # 它为什么在 `CommitFacts`
//!
//! 它读当天已经落库的饥饿、死亡与合法性，写一条「今天这个地方的舆论是什么状态」；
//! 放在 `CommitFacts` 才能看到当天最终的饥饿分布，而不是某个更早阶段的中间值。
//!
//! # 确定性
//!
//! 没有随机数、没有浮点、没有 `HashMap` 遍历：人口按 `BTreeMap` 顺序数，扩散按区域 id
//! 排序求和，公式全整数。同一份状态永远得到同一个结果。

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, EventActor, EventEnvelope, KindId, Payload, SchemaVersion, Stage, StateLens,
    SystemId, SystemMetaDescriptor, Tick,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::opinion::{self, Opinion, RumorInput};
use crate::state::WorldState;
use crate::system::{System, SystemContext};

/// 舆论系统的标识符。
pub const SYSTEM_ID: SystemId = SystemId::new(55);

/// 一天等于二十四 tick，与政治、地块、年龄系统同一个时钟。
pub const RUN_EVERY_TICKS: u32 = 24;

/// 注册表登记的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 传言四起的事实标签。
pub const EVENT_KIND_RUMOR_SURGE: &str = "information.rumor_surge";

/// 传言载荷的字节数：信任 u32（4）+ 传言 u32（4）+ 失真 u32（4）。
pub const RUMOR_SURGE_PAYLOAD_LEN: usize = 12;

/// 死亡事实的种类标签（与 `death` 模块同一字符串）。
pub const EVENT_KIND_BEING_DIED: &str = "being.died";

/// 舆论系统的静态描述。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::CommitFacts,
    &[StateLens::Society, StateLens::Polity, StateLens::Narrative],
    &[StateLens::Society, StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 每日更新每个区域的信任、传言与失真，必要时记一次传言四起。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpinionSystem;

impl OpinionSystem {
    /// 创建一个系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for OpinionSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let state = cx.state;
        if state.physical.regions.is_empty() {
            return Ok(());
        }

        let (population, starving) = count_by_region(state, |being| {
            i64::from(being.hunger.get()) >= i64::from(opinion::STARVING_HUNGER_BP)
        });
        let deaths = recent_deaths_by_region(state, cx);
        let crisis = crate::politics::legitimacy::is_crisis(state.polity.legitimacy_bp);

        let mut next: BTreeMap<EntityId, Opinion> = BTreeMap::new();
        for region in state.physical.regions.keys().copied() {
            let current = state.public_opinion.opinion_of(region);
            let censorship = state.public_opinion.censorship_of(region);
            let inflow = spread_inflow(state, region);
            let alive = population.get(&region).copied().unwrap_or(0);
            let rumor = opinion::next_rumor_bp(&RumorInput {
                current_bp: current.rumor_bp,
                starving: starving.get(&region).copied().unwrap_or(0),
                population: alive,
                recent_deaths: deaths.get(&region).copied().unwrap_or(0),
                crisis,
                censorship_bp: censorship,
                inflow_bp: inflow,
            });
            let distortion = opinion::next_distortion_bp(current.distortion_bp, censorship);
            let trust = opinion::next_trust_bp(
                current.trust_bp,
                state.polity.legitimacy_bp,
                rumor,
                distortion,
            );
            next.insert(
                region,
                Opinion {
                    trust_bp: trust,
                    rumor_bp: rumor,
                    distortion_bp: distortion,
                },
            );
        }

        for (region, opinion) in &next {
            let current = state.public_opinion.opinion_of(*region);
            if *opinion != current {
                out.push(Mutation::SetOpinion {
                    region: *region,
                    trust_bp: opinion.trust_bp,
                    rumor_bp: opinion.rumor_bp,
                    distortion_bp: opinion.distortion_bp,
                });
            }
        }

        let year = u64::from(state.rules.ticks_per_day)
            .saturating_mul(u64::from(state.rules.days_per_year));
        for (region, opinion) in &next {
            if !opinion::is_rumor_surge(opinion.rumor_bp) {
                continue;
            }
            if a_surge_is_recent(state, *region, cx.tick.get().saturating_sub(year)) {
                continue;
            }
            let kind = KindId::new(EVENT_KIND_RUMOR_SURGE).map_err(|source| {
                SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: source.to_string(),
                }
            })?;
            let mut payload = Vec::with_capacity(RUMOR_SURGE_PAYLOAD_LEN);
            payload.extend_from_slice(&opinion.trust_bp.to_le_bytes());
            payload.extend_from_slice(&opinion.rumor_bp.to_le_bytes());
            payload.extend_from_slice(&opinion.distortion_bp.to_le_bytes());
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), *region)
                    .with_payload(Payload::new(payload)),
            });
        }

        Ok(())
    }
}

/// 按居民所在地点把活人摊到区域上，返回 `(人口, 满足条件的数)`。
fn count_by_region<F>(
    state: &WorldState,
    predicate: F,
) -> (BTreeMap<EntityId, u32>, BTreeMap<EntityId, u32>)
where
    F: Fn(&crate::state::Being) -> bool,
{
    let mut population: BTreeMap<EntityId, u32> = BTreeMap::new();
    let mut matched: BTreeMap<EntityId, u32> = BTreeMap::new();
    for being in state.society.beings.values() {
        if !being.alive {
            continue;
        }
        let Some(location) = state.physical.locations.get(&being.location) else {
            continue;
        };
        *population.entry(location.region).or_insert(0) += 1;
        if predicate(being) {
            *matched.entry(location.region).or_insert(0) += 1;
        }
    }
    (population, matched)
}

/// 最近一个世界日里每个区域的死亡人数。
///
/// 读折叠历史而不是只读 `Narrative.events`：分块保存会把旧死亡折进
/// `narrative-archive.bin`，只看活日志会把归档里的死亡当成零。R44 之后
/// `history` 是归档的内存镜像，且不进入快照/状态哈希。
fn recent_deaths_by_region(state: &WorldState, cx: &SystemContext<'_>) -> BTreeMap<EntityId, u32> {
    let cutoff = Tick::new(
        cx.tick
            .get()
            .saturating_sub(u64::from(state.rules.ticks_per_day)),
    );
    let mut deaths: BTreeMap<EntityId, u32> = BTreeMap::new();
    for event in state.narrative.folded_events_since(cutoff) {
        if event.kind().as_str() != EVENT_KIND_BEING_DIED {
            continue;
        }
        let Some(being) = state.society.beings.get(&event.subject()) else {
            continue;
        };
        let Some(location) = state.physical.locations.get(&being.location) else {
            continue;
        };
        *deaths.entry(location.region).or_insert(0) += 1;
    }
    deaths
}

/// 其它区域扩散进来的传言总量。
fn spread_inflow(state: &WorldState, region: EntityId) -> u32 {
    let mut inflow = 0u32;
    for other in state.physical.regions.keys().copied() {
        if other == region {
            continue;
        }
        inflow = inflow.saturating_add(opinion::spread_out_bp(
            state.public_opinion.opinion_of(other).rumor_bp,
        ));
    }
    inflow.min(opinion::MAX_BP)
}

/// 该区域在 cutoff 之后是否已经记过一次传言四起。
///
/// 与日死亡窗同一口径：读折叠历史，归档里的旧事实仍占着年窗，
/// 不会因为一次分块保存就重复写一条。
fn a_surge_is_recent(state: &WorldState, region: EntityId, cutoff: u64) -> bool {
    state
        .narrative
        .folded_events_since(Tick::new(cutoff))
        .any(|event| is_surge_for(event, region))
}

/// 一条事实是不是该区域的传言四起。
fn is_surge_for(event: &EventEnvelope, region: EntityId) -> bool {
    event.kind().as_str() == EVENT_KIND_RUMOR_SURGE && event.subject() == region
}

/// 从活日志切片里判断「cutoff 之后该区有没有传言四起」；只给测试用。
#[cfg(test)]
fn surge_within(events: &[EventEnvelope], region: EntityId, cutoff: u64) -> bool {
    events
        .iter()
        .filter(|event| event.tick().get() >= cutoff)
        .any(|event| is_surge_for(event, region))
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::units::BasisPoints;
    use world_domain::{EntityId, EntityKind, EventId, EventSequence, Tick, WorldId};

    use crate::state::{Being, Location, Region};
    use world_domain::units::Grams;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn run(state: &WorldState) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        let context = SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        };
        OpinionSystem::new()
            .run(&context, &mut changes)
            .expect("the opinion system runs");
        changes.as_slice().to_vec()
    }

    /// 一个区域、一个地点、若干居民的世界。
    fn world_with(hunger: i32, alive: bool) -> (WorldState, EntityId, EntityId) {
        let mut state = WorldState::default();
        let region = id(EntityKind::Region, 1);
        let location = id(EntityKind::Location, 1);
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "甲区".to_owned(),
                climate_code: 0,
                food_capacity: Grams::new(0),
                x: 0,
                y: 0,
            },
        );
        state.physical.locations.insert(
            location,
            Location {
                id: location,
                region,
                name: "甲地".to_owned(),
                food_stock: Grams::new(0),
                food_capacity: Grams::new(0),
                regen_per_tick: Grams::new(0),
            },
        );
        let being = Being {
            id: id(EntityKind::Being, 1),
            name: "甲".to_owned(),
            location,
            hunger: BasisPoints::new(hunger),
            energy: BasisPoints::new(5_000),
            alive,
        };
        state.society.beings.insert(being.id, being);
        (state, region, location)
    }

    fn envelope(kind: &str, subject: EntityId, tick: u64, sequence: u32) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::new(tick),
            EventSequence::new(sequence),
            KindId::new(kind).expect("kind id"),
            EventActor::System(SYSTEM_ID),
            subject,
            Payload::new(Vec::new()),
            None,
        )
    }

    #[test]
    fn a_neutral_world_writes_nothing() {
        let (state, _, _) = world_with(0, true);
        assert!(run(&state).is_empty(), "中性区域不该每天写一笔");
    }

    #[test]
    fn an_empty_world_writes_nothing() {
        assert!(run(&WorldState::default()).is_empty());
    }

    #[test]
    fn a_starving_region_gets_rumor_but_keeps_trust_at_neutral_on_day_one() {
        let (state, region, _) = world_with(9_000, true);
        let changes = run(&state);
        assert_eq!(changes.len(), 1, "只有一条舆论变更，没有传言四起事实");
        match &changes[0] {
            Mutation::SetOpinion {
                region: written,
                trust_bp,
                rumor_bp,
                distortion_bp,
            } => {
                assert_eq!(*written, region);
                // 1 个活人全饿 → 饥饿压力 4,000 被 2,000 封顶。
                assert_eq!(*rumor_bp, opinion::STARVING_PRESSURE_CAP_BP);
                assert_eq!(*distortion_bp, 0);
                // 信任向 5,000 靠拢 0，再扣 2,000/200 = 10。
                assert_eq!(*trust_bp, 4_990);
            }
            other => panic!("unexpected mutation: {other:?}"),
        }
    }

    #[test]
    fn a_dead_being_is_not_counted() {
        let (state, _, _) = world_with(9_000, false);
        assert!(run(&state).is_empty());
    }

    #[test]
    fn censorship_suppresses_rumor_and_raises_distortion() {
        let (mut state, region, _) = world_with(9_000, true);
        state.public_opinion.censorship.insert(region, 10_000);
        let changes = run(&state);
        match &changes[0] {
            Mutation::SetOpinion {
                rumor_bp,
                distortion_bp,
                ..
            } => {
                // 2,000（饥饿压力）− 1,250（满格审查）= 750。
                assert_eq!(*rumor_bp, 750);
                assert_eq!(*distortion_bp, 200);
            }
            other => panic!("unexpected mutation: {other:?}"),
        }
    }

    #[test]
    fn rumor_spreads_from_a_neighbour() {
        let (mut state, region, _) = world_with(0, true);
        let other = id(EntityKind::Region, 2);
        state.physical.regions.insert(
            other,
            Region {
                id: other,
                name: "乙区".to_owned(),
                climate_code: 0,
                food_capacity: Grams::new(0),
                x: 0,
                y: 1,
            },
        );
        state.public_opinion.regions.insert(
            other,
            Opinion {
                trust_bp: 5_000,
                rumor_bp: 10_000,
                distortion_bp: 0,
            },
        );
        let changes = run(&state);
        let written = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::SetOpinion {
                    region: r,
                    rumor_bp,
                    ..
                } if *r == region => Some(*rumor_bp),
                _ => None,
            })
            .expect("扩散必须落到本区");
        assert_eq!(written, 30, "10,000 × 3‰ = 30");
    }

    #[test]
    fn a_surge_above_the_threshold_writes_one_fact() {
        let (mut state, region, _) = world_with(9_000, true);
        state.public_opinion.regions.insert(
            region,
            Opinion {
                trust_bp: 5_000,
                rumor_bp: 9_000,
                distortion_bp: 0,
            },
        );
        let changes = run(&state);
        let surges = changes
            .iter()
            .filter(|mutation| {
                matches!(mutation, Mutation::AppendEvent { draft }
                    if draft.kind.as_str() == EVENT_KIND_RUMOR_SURGE && draft.subject == region)
            })
            .count();
        assert_eq!(surges, 1);
    }

    #[test]
    fn a_recent_surge_suppresses_the_next_one_for_a_year() {
        let region = id(EntityKind::Region, 1);
        let fresh = [envelope(EVENT_KIND_RUMOR_SURGE, region, 0, 1)];
        assert!(surge_within(&fresh, region, 0));
        let window = 24 * 365;
        assert!(!surge_within(&fresh, region, window + 1));
        let elsewhere = [envelope(
            EVENT_KIND_RUMOR_SURGE,
            id(EntityKind::Region, 9),
            0,
            2,
        )];
        assert!(!surge_within(&elsewhere, region, 0), "别区的传言不算");
        let other_kind = [envelope("being.died", region, 0, 3)];
        assert!(!surge_within(&other_kind, region, 0), "别的种类不算");
    }

    #[test]
    fn a_surge_in_the_archive_still_suppresses_the_next_one() {
        let (mut state, region, _) = world_with(9_000, true);
        state.public_opinion.regions.insert(
            region,
            Opinion {
                trust_bp: 5_000,
                rumor_bp: 9_000,
                distortion_bp: 0,
            },
        );
        state.meta.tick = Tick::new(2);
        // R44 之后，分块保存会把旧事实折进归档镜像；年窗必须仍然看见它。
        state
            .narrative
            .remember_archive(&[envelope(EVENT_KIND_RUMOR_SURGE, region, 1, 1)]);

        let changes = run(&state);
        let surges = changes
            .iter()
            .filter(|mutation| {
                matches!(mutation, Mutation::AppendEvent { draft }
                    if draft.kind.as_str() == EVENT_KIND_RUMOR_SURGE && draft.subject == region)
            })
            .count();
        assert_eq!(surges, 0, "归档里的传言四起已经占了这个年窗");
    }

    #[test]
    fn deaths_in_the_last_day_raise_rumor() {
        let (mut state, region, _) = world_with(0, true);
        let dead = Being {
            id: id(EntityKind::Being, 2),
            name: "乙".to_owned(),
            location: id(EntityKind::Location, 1),
            hunger: BasisPoints::new(0),
            energy: BasisPoints::new(0),
            alive: false,
        };
        let dead_id = dead.id;
        state.society.beings.insert(dead_id, dead);
        state
            .narrative
            .events
            .push(envelope(EVENT_KIND_BEING_DIED, dead_id, 12, 1));
        state.meta.tick = Tick::new(13);
        let changes = run(&state);
        let written = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::SetOpinion {
                    region: r,
                    rumor_bp,
                    ..
                } if *r == region => Some(*rumor_bp),
                _ => None,
            })
            .expect("近期死亡必须抬传言");
        assert_eq!(written, opinion::DEATH_PRESSURE_BP);
    }

    #[test]
    fn a_death_in_the_archive_still_raises_rumor() {
        let (mut state, region, _) = world_with(0, true);
        let dead = Being {
            id: id(EntityKind::Being, 2),
            name: "乙".to_owned(),
            location: id(EntityKind::Location, 1),
            hunger: BasisPoints::new(0),
            energy: BasisPoints::new(0),
            alive: false,
        };
        let dead_id = dead.id;
        state.society.beings.insert(dead_id, dead);
        state.meta.tick = Tick::new(13);
        // 分块保存后，昨天的死亡只剩归档镜像；日窗不能把它当成零。
        state
            .narrative
            .remember_archive(&[envelope(EVENT_KIND_BEING_DIED, dead_id, 12, 1)]);

        let changes = run(&state);
        let written = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::SetOpinion {
                    region: r,
                    rumor_bp,
                    ..
                } if *r == region => Some(*rumor_bp),
                _ => None,
            })
            .expect("归档里的近期死亡也必须抬传言");
        assert_eq!(written, opinion::DEATH_PRESSURE_BP);
    }
}
