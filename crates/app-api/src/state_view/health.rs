//! 健康层只读投影（R29）：免疫人数、活跃病例、地点医疗容量与三类死亡计数。
//!
//! 数据来源全部是权威状态或事实日志：
//!
//! * 免疫人数来自 [`WorldState::health`]（只数仍活着、且到期日还没到的人）；
//! * 活跃病例来自 `seir` 事实的折叠（E+I，不重复数已经康复/病死）；
//! * 医疗容量来自地点既有的 `life::medical_level`，不是另存一张床位表；
//! * 三类死亡计数来自 `being.death_cause` 的 1 字节原因码。
//!
//! 这不改变任何状态，也不推进 tick；只是把已有事实摊平成前端/CLI 好读的形状。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_sim::death::{DeathCause, EVENT_KIND_DEATH_CAUSE};
use world_sim::health;
use world_sim::seir;
use world_sim::state::WorldState;

use crate::views::display_name;

/// 一个地点的医疗容量与当天占用。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ClinicRow {
    /// 地点的 base32 id。
    pub location: String,
    /// 地点名；状态里查不到时是空串。
    pub location_name: String,
    /// 既有医疗档位，`1..=5`。
    pub medical_level: u8,
    /// 治疗位数量，等于医疗档位；没有地点时为 0。
    pub capacity: u8,
    /// 当天在这个地点的活跃病例数（E+I，仍活着的）。
    pub active_cases: u32,
    /// 排在容量内、按 40% CFR 计的病例数。
    pub treated: u32,
    /// 超出容量、按基线 CFR 计的病例数。
    pub untreated: u32,
}

/// 健康层投影。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct HealthView {
    /// 免疫到期日还没到、且仍活着的人数。
    pub immune_count: u32,
    /// 当前活跃病例总数（E+I）。
    pub active_cases: u32,
    /// 其中潜伏期（E）人数。
    pub exposed: u32,
    /// 其中传染期（I）人数。
    pub infectious: u32,
    /// 每个地点的医疗容量与占用，按地点 id 升序。
    pub clinics: Vec<ClinicRow>,
    /// 已经收口的疾病死亡数（`Disease(6)`）。
    pub disease_deaths: u32,
    /// 已经收口的孕产妇死亡数（`Maternal(8)`）。
    pub maternal_deaths: u32,
    /// 已经收口的婴儿死亡数（`Infant(9)`）。
    pub infant_deaths: u32,
}

/// 构造健康层投影。
#[must_use]
pub fn build(state: &WorldState) -> HealthView {
    let day = world_sim::culture::day_of(state, state.meta.tick);
    let open = seir::open_cases(state.narrative.folded_events());
    let alive_open: Vec<_> = open
        .values()
        .filter(|case| {
            state
                .society
                .beings
                .get(&case.being)
                .is_some_and(|being| being.alive)
        })
        .collect();

    let immune_count = state
        .health
        .immunity_until
        .keys()
        .filter(|id| {
            state
                .society
                .beings
                .get(id)
                .is_some_and(|being| being.alive)
        })
        .filter(|id| state.health.is_immune(**id, day))
        .count();

    let mut by_location: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for case in &alive_open {
        if let Some(being) = state.society.beings.get(&case.being) {
            by_location
                .entry(being.location)
                .or_default()
                .push(case.being);
        }
    }

    let mut clinics = Vec::with_capacity(state.physical.locations.len());
    for (id, location) in &state.physical.locations {
        let level = health::treatment_slots(location.food_capacity);
        let mut cases = by_location.remove(id).unwrap_or_default();
        cases.sort_unstable();
        let active = u32::try_from(cases.len()).unwrap_or(u32::MAX);
        let treated = u32::try_from(cases.len().min(usize::from(level))).unwrap_or(u32::MAX);
        clinics.push(ClinicRow {
            location: id.to_base32(),
            location_name: display_name(state, *id).unwrap_or_default(),
            medical_level: level,
            capacity: level,
            active_cases: active,
            treated,
            untreated: active.saturating_sub(treated),
        });
    }

    let (disease_deaths, maternal_deaths, infant_deaths) = death_counts(state);

    HealthView {
        immune_count: u32::try_from(immune_count).unwrap_or(u32::MAX),
        active_cases: u32::try_from(alive_open.len()).unwrap_or(u32::MAX),
        exposed: u32::try_from(
            alive_open
                .iter()
                .filter(|case| case.stage == seir::CaseStage::Exposed)
                .count(),
        )
        .unwrap_or(u32::MAX),
        infectious: u32::try_from(
            alive_open
                .iter()
                .filter(|case| case.stage == seir::CaseStage::Infectious)
                .count(),
        )
        .unwrap_or(u32::MAX),
        clinics,
        disease_deaths,
        maternal_deaths,
        infant_deaths,
    }
}

/// 从 `being.death_cause` 数三种原因；坏 payload 不计入任何一类。
fn death_counts(state: &WorldState) -> (u32, u32, u32) {
    let mut disease = 0u32;
    let mut maternal = 0u32;
    let mut infant = 0u32;
    for event in state.narrative.folded_events() {
        if event.kind().as_str() != EVENT_KIND_DEATH_CAUSE {
            continue;
        }
        let bytes = event.payload().as_bytes();
        if bytes.len() != 1 {
            continue;
        }
        match DeathCause::from_code(bytes[0]) {
            DeathCause::Disease => disease = disease.saturating_add(1),
            DeathCause::Maternal => maternal = maternal.saturating_add(1),
            DeathCause::Infant => infant = infant.saturating_add(1),
            _ => {}
        }
    }
    (disease, maternal, infant)
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityId, EntityKind, Grams};
    use world_sim::state::{Being, Location, Physical, Region, WorldState};

    use super::*;

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("id")
    }

    fn state() -> WorldState {
        let region = id(EntityKind::Region, 1);
        let location = id(EntityKind::Location, 2);
        let mut state = WorldState {
            physical: Physical {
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
                    location,
                    Location {
                        id: location,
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
            },
            ..WorldState::default()
        };
        for counter in 1..=3 {
            let being = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being,
                Being {
                    id: being,
                    name: format!("B{counter}"),
                    location,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state
    }

    #[test]
    fn capacity_and_treated_follow_the_medical_level() {
        let view = build(&state());
        assert_eq!(view.clinics.len(), 1);
        let clinic = &view.clinics[0];
        assert_eq!(clinic.capacity, 1);
        assert_eq!(clinic.active_cases, 0);
        assert_eq!(clinic.treated, 0);
    }

    #[test]
    fn immune_count_only_counts_living_and_unexpired() {
        let mut state = state();
        let alive = id(EntityKind::Being, 1);
        let dead = id(EntityKind::Being, 2);
        state.health.grant_immunity(alive, 10);
        state.health.grant_immunity(dead, 10);
        if let Some(being) = state.society.beings.get_mut(&dead) {
            being.alive = false;
        }
        state.meta.tick = world_domain::Tick::new(24 * 20);
        state.meta.clock.day_length_ticks = 24;
        assert_eq!(build(&state).immune_count, 1);
        state.meta.tick = world_domain::Tick::new(24 * 200);
        assert_eq!(build(&state).immune_count, 0);
    }

    #[test]
    fn death_counts_read_the_one_byte_cause_events() {
        let mut state = state();
        for (index, cause) in [
            DeathCause::Disease,
            DeathCause::Maternal,
            DeathCause::Infant,
        ]
        .into_iter()
        .enumerate()
        {
            let kind = world_domain::KindId::new(EVENT_KIND_DEATH_CAUSE).expect("kind");
            state
                .narrative
                .events
                .push(world_domain::EventEnvelope::new(
                    world_domain::EventId::new(format!("evt_{index}")).expect("event id"),
                    state.meta.world_id,
                    state.meta.tick,
                    world_domain::EventSequence::new(u32::try_from(index).expect("seq")),
                    kind,
                    world_domain::EventActor::System(world_sim::systems::seir_system::SYSTEM_ID),
                    id(EntityKind::Being, 1),
                    world_domain::Payload::new(vec![cause.code()]),
                    None,
                ));
            state.narrative.next_sequence =
                world_domain::EventSequence::new(u32::try_from(index + 1).expect("seq"));
        }
        let view = build(&state);
        assert_eq!(view.disease_deaths, 1);
        assert_eq!(view.maternal_deaths, 1);
        assert_eq!(view.infant_deaths, 1);
    }
}
