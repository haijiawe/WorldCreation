//! 健康层只读投影（R29，R75 补账本）：免疫人数、活跃病例、地点医疗容量、
//! 三类死亡计数，以及累计感染/康复/出生与观察 CFR/MMR/NMR。
//!
//! 数据来源全部是权威状态或事实日志：
//!
//! * 免疫人数来自 [`WorldState::health`]（只数仍活着、且到期日还没到的人）；
//! * 活跃病例来自 `seir` 事实的折叠（E+I，不重复数已经康复/病死）；
//! * 医疗容量来自地点既有的 `life::medical_level`，不是另存一张床位表；
//! * 三类死亡计数来自 `being.death_cause` 的 1 字节原因码；
//! * R75 的累计感染/康复/SEIR 死亡/出生来自 `seir.*` 与 `being.born` 事实，
//!   观察率只用这些事实做除法，不写回状态、不参与裁决。
//!
//! 这不改变任何状态，也不推进 tick；只是把已有事实摊平成前端/CLI 好读的形状。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::Tick;
use world_sim::death::{DeathCause, EVENT_KIND_DEATH_CAUSE};
use world_sim::event::BIRTH_EVENT_KIND;
use world_sim::health;
use world_sim::seir;
use world_sim::state::WorldState;

use crate::views::display_name;

/// CDC 2016–17 有症状病例的五档年龄标签，与 `health::case_fatality_bp_for_age` 同边界。
const CDC_AGE_BAND_LABELS: [&str; 5] = ["0-4", "5-17", "18-49", "50-64", "65+"];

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

/// 一个 CDC 年龄档的感染与病死账本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct HealthAgeBand {
    /// 年龄标签，`0-4`、`5-17`、`18-49`、`50-64`、`65+`。
    pub label: String,
    /// 该档累计感染数（`seir.exposed`）。
    pub infections: u32,
    /// 该档累计 SEIR 病死数（`seir.died`）。
    pub deaths: u32,
    /// 该档观察 CFR，基点；感染为 0 时是 `null`。
    pub case_fatality_bp: Option<u32>,
}

/// 健康层投影。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct HealthView {
    /// 免疫到期日还没到、且仍活着的人数。
    pub immune_count: u32,
    /// 当前活跃病例总数（E+I）。
    pub active_cases: u32,
    /// 当前仍开着的 SEIR 病例总数（E+I），包含已因非 SEIR 原因死亡、但 SEIR 尚未收口的人。
    pub open_cases: u32,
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
    /// 累计感染数（`seir.exposed`），外部引入与传播都算。
    pub infections: u32,
    /// 累计康复数（`seir.recovered`）。
    pub recoveries: u32,
    /// 累计 SEIR 病死数（`seir.died`），不等于已收口的 `disease_deaths`。
    pub seir_deaths: u32,
    /// 累计出生数（`being.born`），不含开局既有居民的出生台账。
    pub births: u32,
    /// 观察 CFR，基点，`seir_deaths / infections`；无感染时为 `null`。
    pub case_fatality_bp: Option<u32>,
    /// 观察孕产妇死亡率，每 10 万活产 ×100；无出生时为 `null`。
    pub maternal_mortality_per_100_000_x100: Option<u32>,
    /// 观察婴儿死亡率，每千活产 ×100；无出生时为 `null`。
    pub infant_mortality_per_1000_x100: Option<u32>,
    /// `seir.died` 还没有被日界收口成 `being.death_cause` 的数量。
    pub pending_disease_deaths: u32,
    /// CDC 五档年龄别感染/病死账本。
    pub age_bands: Vec<HealthAgeBand>,
    /// 找不到出生台账或 `Life` 的感染数；不猜年龄、不塞进 0 岁。
    pub age_missing_infections: u32,
    /// 找不到出生台账或 `Life` 的 SEIR 病死数。
    pub age_missing_deaths: u32,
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

    let ledger = ledger(state);
    let age_bands = CDC_AGE_BAND_LABELS
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let infections = ledger.band_infections[index];
            let deaths = ledger.band_deaths[index];
            HealthAgeBand {
                label: (*label).to_owned(),
                infections,
                deaths,
                case_fatality_bp: rate_bp(deaths, infections),
            }
        })
        .collect();

    HealthView {
        immune_count: u32::try_from(immune_count).unwrap_or(u32::MAX),
        active_cases: u32::try_from(alive_open.len()).unwrap_or(u32::MAX),
        open_cases: u32::try_from(open.len()).unwrap_or(u32::MAX),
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
        disease_deaths: ledger.disease_deaths,
        maternal_deaths: ledger.maternal_deaths,
        infant_deaths: ledger.infant_deaths,
        infections: ledger.infections,
        recoveries: ledger.recoveries,
        seir_deaths: ledger.seir_deaths,
        births: ledger.births,
        case_fatality_bp: rate_bp(ledger.seir_deaths, ledger.infections),
        maternal_mortality_per_100_000_x100: rate_per_100_000_x100(
            ledger.maternal_deaths,
            ledger.births,
        ),
        infant_mortality_per_1000_x100: rate_per_1000_x100(ledger.infant_deaths, ledger.births),
        pending_disease_deaths: ledger.seir_deaths.saturating_sub(ledger.disease_deaths),
        age_bands,
        age_missing_infections: ledger.age_missing_infections,
        age_missing_deaths: ledger.age_missing_deaths,
    }
}

#[derive(Default)]
struct Ledger {
    infections: u32,
    recoveries: u32,
    seir_deaths: u32,
    births: u32,
    disease_deaths: u32,
    maternal_deaths: u32,
    infant_deaths: u32,
    band_infections: [u32; CDC_AGE_BAND_LABELS.len()],
    band_deaths: [u32; CDC_AGE_BAND_LABELS.len()],
    age_missing_infections: u32,
    age_missing_deaths: u32,
}

/// 扫一遍折叠事实，累计 SEIR 账本、出生与三类死亡原因。
fn ledger(state: &WorldState) -> Ledger {
    let mut out = Ledger::default();
    for event in state.narrative.folded_events() {
        match event.kind().as_str() {
            seir::EVENT_KIND_EXPOSED => {
                out.infections = out.infections.saturating_add(1);
                count_band(
                    state,
                    event.subject(),
                    event.tick(),
                    &mut out.band_infections,
                    &mut out.age_missing_infections,
                );
            }
            seir::EVENT_KIND_RECOVERED => {
                out.recoveries = out.recoveries.saturating_add(1);
            }
            seir::EVENT_KIND_DIED => {
                out.seir_deaths = out.seir_deaths.saturating_add(1);
                count_band(
                    state,
                    event.subject(),
                    event.tick(),
                    &mut out.band_deaths,
                    &mut out.age_missing_deaths,
                );
            }
            BIRTH_EVENT_KIND => {
                out.births = out.births.saturating_add(1);
            }
            EVENT_KIND_DEATH_CAUSE => {
                let bytes = event.payload().as_bytes();
                if bytes.len() != 1 {
                    continue;
                }
                match DeathCause::from_code(bytes[0]) {
                    DeathCause::Disease => {
                        out.disease_deaths = out.disease_deaths.saturating_add(1);
                    }
                    DeathCause::Maternal => {
                        out.maternal_deaths = out.maternal_deaths.saturating_add(1);
                    }
                    DeathCause::Infant => {
                        out.infant_deaths = out.infant_deaths.saturating_add(1);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out
}

/// 把一次 SEIR 事实按发生时的年龄归入 CDC 五档。
fn count_band(
    state: &WorldState,
    being: world_domain::EntityId,
    tick: Tick,
    bands: &mut [u32; CDC_AGE_BAND_LABELS.len()],
    missing: &mut u32,
) {
    match age_days_at(state, being, tick) {
        Some(days) => {
            let days_per_year = u32::from(state.meta.clock.days_per_year.max(1));
            let index = cdc_band_index(days / days_per_year);
            bands[index] = bands[index].saturating_add(1);
        }
        None => *missing = missing.saturating_add(1),
    }
}

/// 事实发生时的年龄（天）：出生台账优先，缺台账回退到 `Life`，两者都没有返回 `None`。
fn age_days_at(state: &WorldState, being: world_domain::EntityId, tick: Tick) -> Option<u32> {
    if let Some(record) = state.society.births.get(&being) {
        let day = i64::from(world_sim::culture::day_of(state, tick));
        let age = day.saturating_sub(record.birth_day);
        return Some(u32::try_from(age.max(0)).unwrap_or(u32::MAX));
    }
    let life = state.society.lives.get(&being)?;
    let ticks_per_day = i64::from(state.meta.clock.day_length_ticks.max(1));
    let current = i64::try_from(state.meta.tick.get()).unwrap_or(i64::MAX);
    let event = i64::try_from(tick.get()).unwrap_or(i64::MAX);
    let elapsed = current.saturating_sub(event) / ticks_per_day;
    let age = i64::from(life.age_days).saturating_sub(elapsed);
    Some(u32::try_from(age.max(0)).unwrap_or(u32::MAX))
}

/// CDC 五档：`0-4`、`5-17`、`18-49`、`50-64`、`65+`。
fn cdc_band_index(age_years: u32) -> usize {
    match age_years {
        0..=4 => 0,
        5..=17 => 1,
        18..=49 => 2,
        50..=64 => 3,
        _ => 4,
    }
}

/// 观察 CFR，基点。
fn rate_bp(numerator: u32, denominator: u32) -> Option<u32> {
    if denominator == 0 {
        return None;
    }
    Some(u32::try_from(u64::from(numerator) * 10_000 / u64::from(denominator)).unwrap_or(u32::MAX))
}

/// 观察孕产妇死亡率，每 10 万活产 ×100。
fn rate_per_100_000_x100(numerator: u32, denominator: u32) -> Option<u32> {
    if denominator == 0 {
        return None;
    }
    Some(
        u32::try_from(u64::from(numerator) * 10_000_000 / u64::from(denominator))
            .unwrap_or(u32::MAX),
    )
}

/// 观察婴儿死亡率，每千活产 ×100。
fn rate_per_1000_x100(numerator: u32, denominator: u32) -> Option<u32> {
    if denominator == 0 {
        return None;
    }
    Some(u32::try_from(u64::from(numerator) * 100_000 / u64::from(denominator)).unwrap_or(u32::MAX))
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

    fn push_event(
        state: &mut WorldState,
        sequence: u32,
        kind: &str,
        subject: EntityId,
        tick: u64,
        payload: Vec<u8>,
    ) {
        state
            .narrative
            .events
            .push(world_domain::EventEnvelope::new(
                world_domain::EventId::new(format!("evt_{sequence}")).expect("event id"),
                state.meta.world_id,
                Tick::new(tick),
                world_domain::EventSequence::new(sequence),
                world_domain::KindId::new(kind).expect("kind"),
                world_domain::EventActor::System(world_sim::systems::seir_system::SYSTEM_ID),
                subject,
                world_domain::Payload::new(payload),
                None,
            ));
        state.narrative.next_sequence = world_domain::EventSequence::new(sequence + 1);
    }

    fn seir_event(
        state: &mut WorldState,
        sequence: u32,
        kind: seir::TransitionKind,
        subject: EntityId,
        tick: u64,
    ) {
        let day = u32::try_from(tick / u64::from(state.meta.clock.day_length_ticks.max(1)))
            .unwrap_or(u32::MAX);
        let payload = seir::Transition {
            from: subject,
            to: subject,
            kind,
            day,
        }
        .to_payload();
        push_event(state, sequence, kind.event_kind(), subject, tick, payload);
    }

    fn birth_event(state: &mut WorldState, sequence: u32, tick: u64, newborn: EntityId) {
        let mut payload = Vec::with_capacity(24);
        payload.extend_from_slice(&tick.to_le_bytes());
        payload.extend_from_slice(&newborn.raw().to_le_bytes());
        push_event(state, sequence, BIRTH_EVENT_KIND, newborn, tick, payload);
    }

    fn death_cause_event(
        state: &mut WorldState,
        sequence: u32,
        subject: EntityId,
        tick: u64,
        cause: DeathCause,
    ) {
        push_event(
            state,
            sequence,
            EVENT_KIND_DEATH_CAUSE,
            subject,
            tick,
            vec![cause.code()],
        );
    }

    fn add_person(state: &mut WorldState, counter: u128, age_days: u32) -> EntityId {
        let being = id(EntityKind::Being, counter);
        let location = id(EntityKind::Location, 2);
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
        state
            .society
            .lives
            .insert(being, world_sim::aging::Life::new(age_days, 98 * 365));
        if let Ok(record) = world_sim::birth::founder_record(state, being, age_days) {
            state.society.births.insert(being, record);
        }
        being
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

    #[test]
    fn ledger_counts_infections_recoveries_seir_deaths_and_births() {
        let mut state = state();
        state.meta.clock.day_length_ticks = 1;
        state.meta.clock.days_per_year = 365;
        state.meta.tick = Tick::new(10);
        let adult = add_person(&mut state, 10, 30 * 365);
        let child = add_person(&mut state, 11, 2 * 365);

        seir_event(&mut state, 0, seir::TransitionKind::Exposed, adult, 1);
        seir_event(&mut state, 1, seir::TransitionKind::Infectious, adult, 2);
        seir_event(&mut state, 2, seir::TransitionKind::Recovered, adult, 6);
        seir_event(&mut state, 3, seir::TransitionKind::Exposed, child, 1);
        seir_event(&mut state, 4, seir::TransitionKind::Infectious, child, 3);
        seir_event(&mut state, 5, seir::TransitionKind::Died, child, 7);
        birth_event(&mut state, 6, 4, adult);
        death_cause_event(&mut state, 7, child, 8, DeathCause::Disease);

        let view = build(&state);
        assert_eq!(view.infections, 2);
        assert_eq!(view.recoveries, 1);
        assert_eq!(view.seir_deaths, 1);
        assert_eq!(view.open_cases, 0);
        assert_eq!(view.active_cases, 0);
        assert_eq!(view.births, 1);
        assert_eq!(view.disease_deaths, 1);
        assert_eq!(view.pending_disease_deaths, 0);
        assert_eq!(view.case_fatality_bp, Some(5_000));
        assert_eq!(view.age_missing_infections, 0);
        assert_eq!(view.age_missing_deaths, 0);
        assert_eq!(view.age_bands[0].infections, 1);
        assert_eq!(view.age_bands[0].deaths, 1);
        assert_eq!(view.age_bands[0].case_fatality_bp, Some(10_000));
        assert_eq!(view.age_bands[2].infections, 1);
        assert_eq!(view.age_bands[2].deaths, 0);
    }

    #[test]
    fn open_cases_include_cases_closed_by_a_non_seir_death() {
        let mut state = state();
        state.meta.clock.day_length_ticks = 1;
        state.meta.clock.days_per_year = 365;
        state.meta.tick = Tick::new(10);
        let person = add_person(&mut state, 30, 30 * 365);

        seir_event(&mut state, 0, seir::TransitionKind::Exposed, person, 1);
        death_cause_event(&mut state, 1, person, 5, DeathCause::War);
        state.society.beings.get_mut(&person).expect("person").alive = false;

        let view = build(&state);
        assert_eq!(view.infections, 1);
        assert_eq!(view.recoveries, 0);
        assert_eq!(view.seir_deaths, 0);
        assert_eq!(view.open_cases, 1);
        assert_eq!(view.active_cases, 0);
        assert_eq!(view.disease_deaths, 0);
        assert_eq!(view.pending_disease_deaths, 0);
        assert_eq!(
            view.infections - view.recoveries - view.seir_deaths,
            view.open_cases
        );
    }

    #[test]
    fn maternal_and_infant_rates_use_live_births_as_the_denominator() {
        let mut state = state();
        state.meta.clock.day_length_ticks = 1;
        state.meta.clock.days_per_year = 365;
        state.meta.tick = Tick::new(10);
        let mother = add_person(&mut state, 20, 30 * 365);
        let baby = add_person(&mut state, 21, 0);
        let other = add_person(&mut state, 22, 0);
        birth_event(&mut state, 0, 1, baby);
        birth_event(&mut state, 1, 2, other);
        death_cause_event(&mut state, 2, mother, 3, DeathCause::Maternal);
        death_cause_event(&mut state, 3, baby, 4, DeathCause::Infant);
        for (index, subject) in [mother, baby, other].into_iter().enumerate() {
            seir_event(
                &mut state,
                u32::try_from(index + 4).expect("seq"),
                seir::TransitionKind::Exposed,
                subject,
                5,
            );
        }
        seir_event(&mut state, 7, seir::TransitionKind::Died, mother, 6);
        death_cause_event(&mut state, 8, mother, 7, DeathCause::Disease);

        let view = build(&state);
        assert_eq!(view.infections, 3);
        assert_eq!(view.seir_deaths, 1);
        assert_eq!(view.open_cases, 2);
        assert_eq!(view.active_cases, 2);
        assert_eq!(view.disease_deaths, 1);
        assert_eq!(view.births, 2);
        assert_eq!(view.maternal_deaths, 1);
        assert_eq!(view.infant_deaths, 1);
        assert_eq!(view.maternal_mortality_per_100_000_x100, Some(5_000_000));
        assert_eq!(view.infant_mortality_per_1000_x100, Some(50_000));
        assert_eq!(view.pending_disease_deaths, 0);
        assert_eq!(view.case_fatality_bp, Some(3_333));
    }

    #[test]
    fn age_bands_follow_cdc_boundaries_and_missing_ages_are_counted() {
        let mut state = state();
        state.meta.clock.day_length_ticks = 1;
        state.meta.clock.days_per_year = 365;
        state.meta.tick = Tick::new(1);
        for (counter, age) in [0u32, 4, 5, 17, 18, 49, 50, 64, 65].into_iter().enumerate() {
            let being = add_person(
                &mut state,
                u128::try_from(counter + 30).expect("counter"),
                age * 365,
            );
            seir_event(
                &mut state,
                u32::try_from(counter).expect("seq"),
                seir::TransitionKind::Exposed,
                being,
                0,
            );
        }
        let missing = id(EntityKind::Being, 99);
        state.society.beings.insert(
            missing,
            Being {
                id: missing,
                name: "no-age".to_owned(),
                location: id(EntityKind::Location, 2),
                hunger: BasisPoints::ZERO,
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        );
        seir_event(&mut state, 20, seir::TransitionKind::Exposed, missing, 0);

        let view = build(&state);
        assert_eq!(view.infections, 10);
        assert_eq!(view.age_missing_infections, 1);
        assert_eq!(view.age_bands[0].infections, 2, "0 and 4");
        assert_eq!(view.age_bands[1].infections, 2, "5 and 17");
        assert_eq!(view.age_bands[2].infections, 2, "18 and 49");
        assert_eq!(view.age_bands[3].infections, 2, "50 and 64");
        assert_eq!(view.age_bands[4].infections, 1, "65+");
    }

    #[test]
    fn zero_denominators_return_none_instead_of_zero() {
        assert_eq!(rate_bp(0, 0), None);
        assert_eq!(rate_per_100_000_x100(0, 0), None);
        assert_eq!(rate_per_1000_x100(0, 0), None);
    }
}
