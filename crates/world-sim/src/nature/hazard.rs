//! Disasters and plagues: what can strike a region, how hard, how long it runs, and — the rule
//! that makes the whole thing testable — that striking twice is impossible.
//!
//! A disaster's lifetime is not a stored object. It is derived from its own start and recovered
//! events: a start event without a later recovered event is a running disaster, and its end day
//! is `start_day + duration_days(magnitude)`. Two consequences follow, and both are enforced by
//! tests:
//!
//! * **Idempotence.** Before a start is emitted the system asks [`has_active_disaster`], which
//!   sees the unclosed start and refuses, so a region cannot be hit twice by the same disaster.
//! * **Lifecycle.** A running event past its end day can be closed exactly once, because the
//!   recovered event is itself the proof that the close already happened.

use std::collections::BTreeMap;

use world_domain::EntityId;

use crate::state::WorldState;

use super::geography::{Terrain, terrain};
use super::{
    EVENT_KIND_DISASTER_RECOVERED, EVENT_KIND_DISASTER_START, EVENT_KIND_PLAGUE_RECOVERED,
    EVENT_KIND_PLAGUE_START, EVENT_SCAN_WINDOW, PayloadReader,
};

/// One kind of disaster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisasterKind {
    /// An earthquake: anywhere, no terrain requirement.
    Earthquake,
    /// A volcanic eruption: mountains and volcanic terrain only.
    Volcano,
    /// A tsunami: coastal regions only.
    Tsunami,
    /// A typhoon: coastal regions, summer and autumn.
    Typhoon,
    /// A flood: low, wet terrain, spring and summer.
    Flood,
    /// A meteor strike: anywhere, extremely rare.
    Meteor,
}

impl DisasterKind {
    /// Every kind, in code order.
    pub const ALL: [Self; 6] = [
        Self::Earthquake,
        Self::Volcano,
        Self::Tsunami,
        Self::Typhoon,
        Self::Flood,
        Self::Meteor,
    ];

    /// How many kinds there are.
    pub const COUNT: usize = Self::ALL.len();

    /// The stable code of the kind.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Earthquake => 0,
            Self::Volcano => 1,
            Self::Tsunami => 2,
            Self::Typhoon => 3,
            Self::Flood => 4,
            Self::Meteor => 5,
        }
    }

    /// The stable spelling of the kind.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Earthquake => "earthquake",
            Self::Volcano => "volcano",
            Self::Tsunami => "tsunami",
            Self::Typhoon => "typhoon",
            Self::Flood => "flood",
            Self::Meteor => "meteor",
        }
    }

    /// Looks a kind up by code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Earthquake),
            1 => Some(Self::Volcano),
            2 => Some(Self::Tsunami),
            3 => Some(Self::Typhoon),
            4 => Some(Self::Flood),
            5 => Some(Self::Meteor),
            _ => None,
        }
    }
}

/// The chance of each disaster kind on a day it is rolled for, in basis points.
///
/// Indexed by [`DisasterKind::code`]. Typhoons and floods are the common hazards, meteors the
/// rare one: outer space does not care about terrain, so a meteor is legal anywhere but almost
/// never happens.
pub const DISASTER_PROBABILITY_BP: [i32; DisasterKind::COUNT] = [30, 50, 40, 200, 300, 5];

/// The highest magnitude a disaster can roll.
pub const MAGNITUDE_MAX: u8 = 10;

/// The magnitude below which a disaster is not even worth a chronicle entry.
pub const CHRONICLE_MAGNITUDE_THRESHOLD: u8 = 5;

/// The magnitude at which a disaster becomes a catastrophe.
pub const CATASTROPHE_MAGNITUDE_THRESHOLD: u8 = 7;

/// Active days per magnitude point.
pub const DURATION_DAYS_PER_MAGNITUDE: u64 = 10;

/// The days a region spends recovering after a disaster ends.
pub const RECOVERY_DAYS: u64 = 90;

/// Population loss per magnitude point, in basis points.
pub const POPULATION_LOSS_PER_MAGNITUDE_BP: i32 = 500;

/// The population loss cap, in basis points: half the beings in a region.
pub const POPULATION_LOSS_CAP_BP: i32 = 5_000;

/// Output loss per magnitude point, in basis points.
pub const OUTPUT_LOSS_PER_MAGNITUDE_BP: i32 = 500;

/// The floor a disaster leaves on a region's output modifier, in basis points.
pub const OUTPUT_MODIFIER_FLOOR_BP: i32 = 5_000;

/// Environmental degradation per magnitude point.
pub const DEGRADATION_PER_MAGNITUDE: u8 = 10;

/// Plague duration, in days.
pub const PLAGUE_DURATION_DAYS: u64 = 6;

/// The chance a plague starts on a rolled day, in basis points.
pub const PLAGUE_BASE_TRIGGER_BP: i32 = 1_500;

/// The chance an exposed being is infected, in basis points.
pub const PLAGUE_INFECTION_BP: i32 = 2_500;

/// The chance a plague spreads to a neighbouring region, in basis points.
pub const PLAGUE_SPREAD_BP: i32 = 1_200;

/// The death chance multiplier a plague applies to a being, in basis points of the base chance.
pub const PLAGUE_DEATH_MULTIPLIER_BP: i32 = 2_500;

/// The being count above which a plague can take hold at all.
pub const PLAGUE_DENSITY_THRESHOLD: usize = 20;

/// A running disaster, as folded from the event log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisasterRecord {
    /// The kind of disaster.
    pub kind: DisasterKind,
    /// The region it struck.
    pub region: EntityId,
    /// How hard it hit, `1..=10`.
    pub magnitude: u8,
    /// The absolute day it started.
    pub start_day: u64,
    /// The absolute day it stops being active.
    pub end_day: u64,
}

impl DisasterRecord {
    /// Returns `true` while the disaster is still running on `day`.
    #[must_use]
    pub const fn is_active(self, day: u64) -> bool {
        day < self.end_day
    }

    /// Returns `true` while the region is recovering after the disaster.
    ///
    /// Recovery starts when the disaster ends and lasts [`RECOVERY_DAYS`], so the two windows are
    /// disjoint and there is no day on which a region is both being hit and healing.
    #[must_use]
    pub const fn is_recovering(self, day: u64) -> bool {
        day >= self.end_day && day < self.end_day.saturating_add(RECOVERY_DAYS)
    }

    /// Returns `true` when the region is past the recovery window.
    #[must_use]
    pub const fn is_past(self, day: u64) -> bool {
        day >= self.end_day.saturating_add(RECOVERY_DAYS)
    }
}

/// Rolls a magnitude from a draw: always `1..=10`, one tenth per step.
#[must_use]
pub fn roll_magnitude(roll: u32) -> u8 {
    let raw = u8::try_from(roll % u32::from(MAGNITUDE_MAX)).unwrap_or(0);
    raw.saturating_add(1).min(MAGNITUDE_MAX)
}

/// How many days a disaster of this magnitude stays active.
#[must_use]
pub fn duration_days(magnitude: u8) -> u64 {
    u64::from(magnitude.clamp(1, MAGNITUDE_MAX)).saturating_mul(DURATION_DAYS_PER_MAGNITUDE)
}

/// The population fraction lost, in basis points, capped at half.
#[must_use]
pub fn population_loss_bp(magnitude: u8) -> i32 {
    i32::from(magnitude.clamp(0, MAGNITUDE_MAX))
        .saturating_mul(POPULATION_LOSS_PER_MAGNITUDE_BP)
        .min(POPULATION_LOSS_CAP_BP)
}

/// The output modifier a region keeps while a disaster runs, in basis points.
#[must_use]
pub fn output_modifier_bp(magnitude: u8) -> i32 {
    (super::FULL_SCALE_BP
        - i32::from(magnitude.clamp(0, MAGNITUDE_MAX)).saturating_mul(OUTPUT_LOSS_PER_MAGNITUDE_BP))
    .max(OUTPUT_MODIFIER_FLOOR_BP)
}

/// The environmental degradation a disaster adds.
#[must_use]
pub fn degradation_delta(magnitude: u8) -> u8 {
    u8::try_from(
        i32::from(magnitude.clamp(0, MAGNITUDE_MAX))
            .saturating_mul(i32::from(DEGRADATION_PER_MAGNITUDE)),
    )
    .unwrap_or(100)
    .min(super::environment::DEGRADATION_MAX)
}

/// Returns `true` when a disaster of this magnitude counts as a catastrophe.
#[must_use]
pub const fn is_catastrophe(magnitude: u8) -> bool {
    magnitude >= CATASTROPHE_MAGNITUDE_THRESHOLD
}

/// Returns `true` when a disaster of this magnitude is worth a chronicle entry.
#[must_use]
pub const fn is_chronicle_worthy(magnitude: u8) -> bool {
    magnitude >= CHRONICLE_MAGNITUDE_THRESHOLD
}

/// Returns `true` when a disaster kind is allowed to strike this terrain and season.
///
/// This is the gate that makes geography matter: a volcano in a swamp or a typhoon in winter is
/// not improbable, it is impossible.
#[must_use]
pub fn gate(kind: DisasterKind, terrain: Terrain, season: usize, has_coast: bool) -> bool {
    let summer_or_autumn = season == 1 || season == 2;
    let spring_or_summer = season == 0 || season == 1;
    match kind {
        DisasterKind::Earthquake | DisasterKind::Meteor => true,
        DisasterKind::Volcano => terrain.erupts(),
        DisasterKind::Tsunami => has_coast,
        DisasterKind::Typhoon => has_coast && summer_or_autumn,
        DisasterKind::Flood => terrain.floods() && spring_or_summer,
    }
}

/// The payload of a disaster start event.
#[must_use]
pub fn disaster_payload(
    kind: DisasterKind,
    magnitude: u8,
    start_day: u64,
    end_day: u64,
) -> Vec<u8> {
    let mut payload = Vec::with_capacity(18);
    payload.push(kind.code());
    payload.push(magnitude);
    payload.extend_from_slice(&start_day.to_le_bytes());
    payload.extend_from_slice(&end_day.to_le_bytes());
    payload
}

/// Reads a disaster start payload back.
#[must_use]
pub fn read_disaster_payload(
    payload: &world_domain::Payload,
    region: EntityId,
) -> Option<DisasterRecord> {
    let mut reader = PayloadReader::new(payload);
    let kind = DisasterKind::from_code(reader.u8()?)?;
    let magnitude = reader.u8()?;
    let start_day = reader.u64()?;
    let end_day = reader.u64()?;
    Some(DisasterRecord {
        kind,
        region,
        magnitude,
        start_day,
        end_day,
    })
}

/// The running disasters in the world, folded from the event log.
///
/// One record per region at most. A start whose streak has been closed by a recovered event is
/// not running, and a start that arrives while the region is already hit is ignored: the record
/// that stands is the first start of the open streak.
#[must_use]
pub fn active_disasters(state: &WorldState) -> Vec<DisasterRecord> {
    // The log is folded oldest-first as a per-region state machine. Direction matters: a start is
    // only accepted when the region is idle, so the first start of a streak is the record that
    // stands and a duplicate cannot change its magnitude, start day or end day. A recovered event
    // returns the region to idle, which is what lets the *next* disaster begin while keeping the
    // duplicate start inert. Folding newest-first instead would make the duplicate win, which is
    // exactly the non-idempotent behaviour this rule exists to prevent.
    let events = &state.narrative.events;
    let first = events.len().saturating_sub(EVENT_SCAN_WINDOW);
    let mut running: BTreeMap<EntityId, DisasterRecord> = BTreeMap::new();
    for event in &events[first..] {
        let subject = event.subject();
        let kind = event.kind().as_str();
        if kind == EVENT_KIND_DISASTER_RECOVERED {
            running.remove(&subject);
        } else if kind == EVENT_KIND_DISASTER_START
            && !running.contains_key(&subject)
            && let Some(record) = read_disaster_payload(event.payload(), subject)
        {
            let _ = running.insert(subject, record);
        }
    }
    running.into_values().collect()
}

/// Returns `true` when a region is currently being hit by a disaster.
///
/// This is the idempotence gate: a caller that respects it cannot emit a second start, because
/// the fold above keeps reporting the unclosed start for as long as it stands.
#[must_use]
pub fn has_active_disaster(state: &WorldState, region: EntityId) -> bool {
    active_disasters(state)
        .iter()
        .any(|record| record.region == region)
}

/// The running disaster in a region, if any.
#[must_use]
pub fn active_disaster_in(state: &WorldState, region: EntityId) -> Option<DisasterRecord> {
    active_disasters(state)
        .into_iter()
        .find(|record| record.region == region)
}

/// Returns `true` when a running disaster has outlived its duration and may be closed.
///
/// Closing is separate from being active because the close is a decision (emit a recovered
/// event) and the active check is a fact.
#[must_use]
pub fn is_due_for_recovery(record: DisasterRecord, day: u64) -> bool {
    day >= record.end_day
}

/// The payload of a plague start event: the start day and the end day.
#[must_use]
pub fn plague_payload(start_day: u64, end_day: u64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(16);
    payload.extend_from_slice(&start_day.to_le_bytes());
    payload.extend_from_slice(&end_day.to_le_bytes());
    payload
}

/// Reads a plague payload.
#[must_use]
pub fn read_plague_payload(payload: &world_domain::Payload) -> Option<(u64, u64)> {
    let mut reader = PayloadReader::new(payload);
    let start = reader.u64()?;
    let end = reader.u64()?;
    Some((start, end))
}

/// The running plague in a region, if any: its start day and its end day.
///
/// Folded oldest-first with the same state machine as [`active_disasters`]: a plague that is
/// already running ignores a duplicate start, and a recovered event returns the region to idle so
/// the next outbreak can begin.
#[must_use]
pub fn plague_record(state: &WorldState, region: EntityId) -> Option<(u64, u64)> {
    let events = &state.narrative.events;
    let first = events.len().saturating_sub(EVENT_SCAN_WINDOW);
    let mut running: Option<(u64, u64)> = None;
    for event in &events[first..] {
        if event.subject() != region {
            continue;
        }
        match event.kind().as_str() {
            EVENT_KIND_PLAGUE_RECOVERED => running = None,
            EVENT_KIND_PLAGUE_START if running.is_none() => {
                running = read_plague_payload(event.payload());
            }
            _ => {}
        }
    }
    running
}

/// Returns `true` when a plague is running in a region.
#[must_use]
pub fn plague_active(state: &WorldState, region: EntityId) -> bool {
    plague_record(state, region).is_some()
}

/// Returns `true` when a plague has run its course and may be closed.
#[must_use]
pub fn plague_due_for_recovery(state: &WorldState, region: EntityId, day: u64) -> bool {
    plague_record(state, region).is_some_and(|(_start, end)| day >= end)
}
/// The chance a plague starts, given the local density and the day's draw.
///
/// Density gates the event: a plague cannot start in a region with too few beings to sustain it,
/// which is what stops a plague from being a purely random light show.
#[must_use]
pub fn plague_trigger_bp(regional_beings: usize, roll_bp: i32) -> Option<usize> {
    if regional_beings < PLAGUE_DENSITY_THRESHOLD {
        return None;
    }
    if roll_bp < PLAGUE_BASE_TRIGGER_BP {
        Some(0)
    } else {
        None
    }
}

/// The terrain a disaster would strike, for callers that only have a region.
#[must_use]
pub fn disaster_terrain(state: &WorldState, region: EntityId) -> Terrain {
    terrain(state, region)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::EventDraft;
    use crate::event::append;
    use crate::state::{Region, WorldState};

    use world_domain::{EntityKind, Grams, KindId, Payload, Tick};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn world() -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 3;
        for counter in 1..=2u128 {
            let region = id(EntityKind::Region, counter);
            state.physical.regions.insert(
                region,
                Region {
                    id: region,
                    name: format!("region-{counter}"),
                    climate_code: 8,
                    food_capacity: Grams::new(500),
                    x: 0,
                    y: 0,
                },
            );
        }
        state
    }

    fn push(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
        let draft = EventDraft::new(
            KindId::new(kind).expect("kind"),
            world_domain::EventActor::System(crate::systems::nature_life_system::SYSTEM_ID),
            subject,
        )
        .with_payload(Payload::new(payload));
        append(state, Tick::new(0), &draft).expect("append");
    }

    #[test]
    fn magnitudes_are_always_in_range() {
        for roll in 0..1_000u32 {
            let magnitude = roll_magnitude(roll);
            assert!((1..=MAGNITUDE_MAX).contains(&magnitude));
        }
        // Ten consecutive rolls cover the whole range once.
        let mut seen = [false; 11];
        for roll in 0..10u32 {
            seen[usize::from(roll_magnitude(roll))] = true;
        }
        assert!(seen[1..=10].iter().all(|value| *value));
    }

    #[test]
    fn severity_scales_and_caps() {
        assert_eq!(population_loss_bp(1), 500);
        assert_eq!(population_loss_bp(10), POPULATION_LOSS_CAP_BP);
        assert_eq!(population_loss_bp(10), 5_000);
        assert!(output_modifier_bp(10) >= OUTPUT_MODIFIER_FLOOR_BP);
        assert_eq!(output_modifier_bp(0), super::super::FULL_SCALE_BP);
        assert_eq!(degradation_delta(1), 10);
        assert_eq!(
            degradation_delta(10),
            super::super::environment::DEGRADATION_MAX
        );
        assert!(is_catastrophe(7));
        assert!(!is_catastrophe(6));
        assert!(is_chronicle_worthy(5));
        assert!(!is_chronicle_worthy(4));
        assert_eq!(duration_days(3), 30);
        assert_eq!(
            duration_days(0),
            10,
            "a zero magnitude still runs a day-set"
        );
    }

    #[test]
    fn terrain_and_season_gate_what_can_strike() {
        assert!(gate(DisasterKind::Earthquake, Terrain::Plains, 0, false));
        assert!(gate(DisasterKind::Meteor, Terrain::Swamp, 3, false));
        assert!(!gate(DisasterKind::Volcano, Terrain::Swamp, 0, false));
        assert!(gate(DisasterKind::Volcano, Terrain::Volcanic, 3, false));
        assert!(gate(DisasterKind::Volcano, Terrain::Mountains, 3, false));
        assert!(!gate(DisasterKind::Flood, Terrain::Mountains, 0, false));
        assert!(gate(DisasterKind::Flood, Terrain::Plains, 0, false));
        assert!(
            !gate(DisasterKind::Flood, Terrain::Plains, 3, false),
            "not in winter"
        );
        assert!(
            !gate(DisasterKind::Typhoon, Terrain::Plains, 1, false),
            "needs a coast"
        );
        assert!(gate(DisasterKind::Typhoon, Terrain::Coastal, 1, true));
        assert!(
            !gate(DisasterKind::Typhoon, Terrain::Coastal, 3, true),
            "not in winter"
        );
        assert!(!gate(DisasterKind::Tsunami, Terrain::Coastal, 1, false));
    }

    #[test]
    fn a_disasters_phases_are_disjoint_and_ordered() {
        let record = DisasterRecord {
            kind: DisasterKind::Flood,
            region: id(EntityKind::Region, 1),
            magnitude: 3,
            start_day: 100,
            end_day: 130,
        };
        assert!(record.is_active(100));
        assert!(record.is_active(129));
        assert!(!record.is_active(130));
        assert!(record.is_recovering(130));
        assert!(record.is_recovering(219));
        assert!(!record.is_recovering(220));
        assert!(record.is_past(220));
        assert!(!record.is_past(219));
        // No day is both active and recovering.
        for day in 0..400u64 {
            assert!(!(record.is_active(day) && record.is_recovering(day)));
        }
    }

    #[test]
    fn one_running_disaster_per_region_and_no_second_start() {
        let mut state = world();
        let region = id(EntityKind::Region, 1);
        push(
            &mut state,
            EVENT_KIND_DISASTER_START,
            region,
            disaster_payload(DisasterKind::Flood, 4, 10, 50),
        );
        assert!(has_active_disaster(&state, region));
        // A second start is ignored by the fold: the idempotence gate sees the first one.
        push(
            &mut state,
            EVENT_KIND_DISASTER_START,
            region,
            disaster_payload(DisasterKind::Flood, 9, 11, 101),
        );
        let active = active_disasters(&state);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].magnitude, 4);
        // A different region is independent.
        assert!(!has_active_disaster(&state, id(EntityKind::Region, 2)));
    }

    #[test]
    fn a_recovered_disaster_is_no_longer_running() {
        let mut state = world();
        let region = id(EntityKind::Region, 1);
        push(
            &mut state,
            EVENT_KIND_DISASTER_START,
            region,
            disaster_payload(DisasterKind::Earthquake, 6, 10, 70),
        );
        assert!(has_active_disaster(&state, region));
        push(
            &mut state,
            EVENT_KIND_DISASTER_RECOVERED,
            region,
            Vec::new(),
        );
        assert!(!has_active_disaster(&state, region));
        assert!(active_disasters(&state).is_empty());
        // After recovery a new disaster may start: the gate is about the running instance, not
        // the region forever.
        push(
            &mut state,
            EVENT_KIND_DISASTER_START,
            region,
            disaster_payload(DisasterKind::Flood, 2, 200, 220),
        );
        assert!(has_active_disaster(&state, region));
    }

    #[test]
    fn recovery_is_due_only_after_the_end_day() {
        let record = DisasterRecord {
            kind: DisasterKind::Typhoon,
            region: id(EntityKind::Region, 1),
            magnitude: 2,
            start_day: 0,
            end_day: 20,
        };
        assert!(!is_due_for_recovery(record, 19));
        assert!(is_due_for_recovery(record, 20));
        assert!(is_due_for_recovery(record, 999));
    }

    #[test]
    fn plague_needs_density_to_start() {
        assert_eq!(plague_trigger_bp(0, 0), None);
        assert_eq!(plague_trigger_bp(PLAGUE_DENSITY_THRESHOLD - 1, 0), None);
        assert_eq!(plague_trigger_bp(PLAGUE_DENSITY_THRESHOLD, 0), Some(0));
        assert_eq!(
            plague_trigger_bp(PLAGUE_DENSITY_THRESHOLD, PLAGUE_BASE_TRIGGER_BP),
            None
        );
    }

    #[test]
    fn a_plague_runs_its_course_and_closes_once() {
        let mut state = world();
        let region = id(EntityKind::Region, 1);
        push(
            &mut state,
            EVENT_KIND_PLAGUE_START,
            region,
            plague_payload(10, 16),
        );
        assert!(plague_active(&state, region));
        assert!(!plague_due_for_recovery(&state, region, 15));
        assert!(plague_due_for_recovery(&state, region, 16));
        push(&mut state, EVENT_KIND_PLAGUE_RECOVERED, region, Vec::new());
        assert!(!plague_active(&state, region));
        assert!(!plague_active(&state, id(EntityKind::Region, 2)));
    }

    #[test]
    fn payloads_round_trip() {
        let payload = Payload::new(disaster_payload(DisasterKind::Volcano, 7, 3, 73));
        let record = read_disaster_payload(&payload, id(EntityKind::Region, 1)).expect("record");
        assert_eq!(record.kind, DisasterKind::Volcano);
        assert_eq!(record.magnitude, 7);
        assert_eq!(record.start_day, 3);
        assert_eq!(record.end_day, 73);
        assert!(
            read_disaster_payload(&Payload::new(Vec::new()), id(EntityKind::Region, 1)).is_none()
        );
        assert_eq!(
            read_plague_payload(&Payload::new(plague_payload(4, 10))),
            Some((4, 10))
        );
    }

    #[test]
    fn disaster_codes_round_trip() {
        for kind in DisasterKind::ALL {
            assert_eq!(DisasterKind::from_code(kind.code()), Some(kind));
            assert!(!kind.as_str().is_empty());
        }
        assert_eq!(DisasterKind::from_code(6), None);
        assert_eq!(DisasterKind::COUNT, 6);
        assert_eq!(DISASTER_PROBABILITY_BP.len(), DisasterKind::COUNT);
    }

    #[test]
    fn every_region_has_a_terrain_to_gate_on() {
        let state = world();
        let terrain = disaster_terrain(&state, id(EntityKind::Region, 1));
        assert!(Terrain::ALL.contains(&terrain));
    }
}
