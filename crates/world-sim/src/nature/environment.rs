//! Environment degradation: the slow damage a region carries after extreme weather or a
//! disaster, and the recovery it earns by being left alone.
//!
//! Degradation is not a field on [`crate::state::Region`]: it is folded out of the `nature.*`
//! event log. A degrade event adds, a recover event subtracts, and the fold clamps to
//! `0..=100`. That has two consequences worth naming:
//!
//! * the level is always explainable from recorded events, so a bug in the fold is visible in
//!   the log rather than hidden in a number nobody can audit;
//! * recovery only ever removes what was recorded, so a region can never "recover" below zero
//!   and an event replay cannot invent degradation that never happened.

use world_domain::EntityId;

use crate::state::WorldState;

use super::{
    EVENT_KIND_ENVIRONMENT_DEGRADE, EVENT_KIND_ENVIRONMENT_RECOVER, PayloadReader, day_index,
    recent_events,
};

/// The worst degradation a region can reach.
pub const DEGRADATION_MAX: u8 = 100;

/// Degradation added by one extreme weather day.
///
/// Twenty extreme days erase a region completely, so a bad decade is felt but a bad week is
/// survivable.
pub const DEGRADE_PER_EXTREME_WEATHER: u8 = 5;

/// Degradation added per point of disaster magnitude: a magnitude-ten disaster adds a hundred,
/// which is total devastation.
pub const DEGRADE_PER_DISASTER_MAGNITUDE: u8 = 10;

/// Degradation added when a species in the region goes extinct.
pub const DEGRADE_PER_EXTINCTION: u8 = 15;

/// Degradation removed per idle day.
pub const RECOVER_PER_DAY: u8 = 2;

/// How many days without further damage must pass before recovery starts.
///
/// The old engine used thirty game days. It is long enough that a player notices the pause and
/// short enough that a scarred region is not permanent.
pub const RECOVER_INACTIVITY_DAYS: u64 = 30;

/// Output penalty per degradation point, in basis points: every point costs one percent.
pub const OUTPUT_PENALTY_BP_PER_POINT: i32 = 100;

/// The degradation a region carries, folded from the event log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegionEnvironment {
    /// How degraded the region is, `0..=100`.
    pub degradation: u8,
    /// The day the most recent degrade event landed, if any is still inside the scan window.
    pub last_degradation_day: Option<u64>,
}

/// Clamps a raw degradation value into the representable range.
#[must_use]
pub fn clamp_degradation(value: i32) -> u8 {
    if value <= 0 {
        0
    } else if value >= i32::from(DEGRADATION_MAX) {
        DEGRADATION_MAX
    } else {
        u8::try_from(value).unwrap_or(DEGRADATION_MAX)
    }
}

/// Applies one damage step, saturating at the maximum.
#[must_use]
pub fn next_degradation(current: u8, delta: u8) -> u8 {
    clamp_degradation(i32::from(current) + i32::from(delta))
}

/// Applies one day of recovery, saturating at zero.
#[must_use]
pub fn recover_degradation(current: u8) -> u8 {
    clamp_degradation(i32::from(current) - i32::from(RECOVER_PER_DAY))
}

/// The harvest multiplier a degradation level implies, in basis points.
///
/// At zero degradation this is a full ten thousand; at a hundred it is zero, so a dead region
/// grows nothing. Monotone by construction, which is what lets a test assert the inequality
/// instead of pinning a table.
#[must_use]
pub fn output_modifier_bp(degradation: u8) -> i32 {
    let penalty = i32::from(degradation).saturating_mul(OUTPUT_PENALTY_BP_PER_POINT);
    (super::FULL_SCALE_BP - penalty).max(0)
}

/// Returns `true` when a region has been quiet long enough to start healing.
///
/// A region that has never been damaged returns `false`: recovery is a response to damage, not
/// a state every region sits in.
#[must_use]
pub fn should_recover(current_day: u64, last_degradation_day: Option<u64>) -> bool {
    match last_degradation_day {
        Some(day) => current_day.saturating_sub(day) >= RECOVER_INACTIVITY_DAYS,
        None => false,
    }
}

/// Folds a region's degradation out of the recent event log.
///
/// One reverse pass over the scan window: newest events first, summing degrade deltas and
/// subtracting recover amounts. Because the fold is a sum, the order of two events of the same
/// kind does not matter, and the clamp is applied once at the end so intermediate values cannot
/// lose information.
#[must_use]
pub fn region_environment(state: &WorldState, region: EntityId) -> RegionEnvironment {
    let mut net: i32 = 0;
    let mut last_degradation_day = None;
    for event in recent_events(state) {
        if event.subject() != region {
            continue;
        }
        let kind = event.kind().as_str();
        let mut reader = PayloadReader::new(event.payload());
        if kind == EVENT_KIND_ENVIRONMENT_DEGRADE {
            let Some(delta) = reader.u8() else { continue };
            let day = reader.u64();
            net += i32::from(delta);
            if last_degradation_day.is_none() {
                last_degradation_day = day;
            }
        } else if kind == EVENT_KIND_ENVIRONMENT_RECOVER {
            let Some(amount) = reader.u8() else { continue };
            net -= i32::from(amount);
        }
    }
    RegionEnvironment {
        degradation: clamp_degradation(net),
        last_degradation_day,
    }
}

/// The payload of a degrade event: the delta, then the absolute day.
#[must_use]
pub fn degrade_payload(delta: u8, day: u64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(9);
    payload.push(delta);
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

/// The payload of a recover event: the amount removed, then the absolute day.
#[must_use]
pub fn recover_payload(amount: u8, day: u64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(9);
    payload.push(amount);
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

/// The day index an event's payload recorded, or `None` when the payload is short.
#[must_use]
pub fn payload_day(payload: &world_domain::Payload) -> Option<u64> {
    let mut reader = PayloadReader::new(payload);
    reader.u8()?;
    reader.u64()
}

/// The day a region was last damaged, read from the clock and the tick.
///
/// A thin wrapper so callers do not repeat the clock lookup or its error handling.
#[must_use]
pub fn current_day(state: &WorldState, tick: world_domain::Tick) -> Option<u64> {
    day_index(&state.meta.clock, tick)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::EventDraft;
    use crate::event::append;
    use crate::state::{Region, WorldState};
    use world_domain::{EntityId, EntityKind, Grams, KindId, Tick};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn region(state: &mut WorldState) -> EntityId {
        let region = id(EntityKind::Region, 1);
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(600),
                x: 0,
                y: 0,
            },
        );
        region
    }

    fn push(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
        let draft = EventDraft::new(
            KindId::new(kind).expect("kind"),
            world_domain::EventActor::System(crate::systems::nature_world_system::SYSTEM_ID),
            subject,
        )
        .with_payload(world_domain::Payload::new(payload));
        append(state, Tick::new(0), &draft).expect("append");
    }

    #[test]
    fn degradation_saturates_and_never_wraps() {
        assert_eq!(next_degradation(0, 5), 5);
        assert_eq!(next_degradation(99, 5), DEGRADATION_MAX);
        assert_eq!(next_degradation(DEGRADATION_MAX, 5), DEGRADATION_MAX);
        assert_eq!(clamp_degradation(-40), 0);
        assert_eq!(clamp_degradation(1_000), DEGRADATION_MAX);
    }

    #[test]
    fn output_falls_by_one_percent_per_point() {
        assert_eq!(output_modifier_bp(0), 10_000);
        assert_eq!(output_modifier_bp(1), 9_900);
        assert_eq!(output_modifier_bp(50), 5_000);
        assert_eq!(output_modifier_bp(99), 100);
        assert_eq!(output_modifier_bp(100), 0);
        // Monotone: more damage never yields more output.
        let mut previous = output_modifier_bp(0);
        for level in 1..=DEGRADATION_MAX {
            let next = output_modifier_bp(level);
            assert!(next <= previous, "level {level} broke monotonicity");
            previous = next;
        }
    }

    #[test]
    fn recovery_waits_for_the_quiet_period() {
        assert!(!should_recover(100, None));
        assert!(!should_recover(129, Some(100)));
        assert!(should_recover(130, Some(100)));
        assert!(should_recover(500, Some(100)));
        // A clock that went backwards never starts recovery.
        assert!(!should_recover(50, Some(100)));
    }

    #[test]
    fn recovery_steps_down_two_points_at_a_time() {
        assert_eq!(recover_degradation(0), 0);
        assert_eq!(recover_degradation(1), 0);
        assert_eq!(recover_degradation(2), 0);
        assert_eq!(recover_degradation(50), 48);
        assert_eq!(recover_degradation(DEGRADATION_MAX), 98);
    }

    #[test]
    fn a_region_folds_its_own_events_only() {
        let mut state = WorldState::default();
        let north = region(&mut state);
        let south = id(EntityKind::Region, 2);
        state.physical.regions.insert(
            south,
            Region {
                id: south,
                name: "south".to_owned(),
                climate_code: 3,
                food_capacity: Grams::new(300),
                x: 0,
                y: 0,
            },
        );
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_DEGRADE,
            north,
            degrade_payload(5, 10),
        );
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_DEGRADE,
            south,
            degrade_payload(40, 10),
        );
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_DEGRADE,
            north,
            degrade_payload(5, 11),
        );

        let north_env = region_environment(&state, north);
        assert_eq!(north_env.degradation, 10);
        assert_eq!(north_env.last_degradation_day, Some(11));
        let south_env = region_environment(&state, south);
        assert_eq!(south_env.degradation, 40);
        assert_eq!(south_env.last_degradation_day, Some(10));
    }

    #[test]
    fn recovery_subtracts_from_the_recorded_damage() {
        let mut state = WorldState::default();
        let north = region(&mut state);
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_DEGRADE,
            north,
            degrade_payload(30, 1),
        );
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_RECOVER,
            north,
            recover_payload(2, 40),
        );
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_RECOVER,
            north,
            recover_payload(2, 41),
        );
        assert_eq!(region_environment(&state, north).degradation, 26);
        // Recovery does not reset the last-damage day: the quiet period is measured from the
        // damage, not from the healing.
        assert_eq!(
            region_environment(&state, north).last_degradation_day,
            Some(1)
        );
    }

    #[test]
    fn healing_more_than_the_damage_never_goes_negative() {
        let mut state = WorldState::default();
        let north = region(&mut state);
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_DEGRADE,
            north,
            degrade_payload(4, 1),
        );
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_RECOVER,
            north,
            recover_payload(50, 40),
        );
        assert_eq!(region_environment(&state, north).degradation, 0);
    }

    #[test]
    fn a_malformed_payload_is_ignored_instead_of_panicking() {
        let mut state = WorldState::default();
        let north = region(&mut state);
        push(
            &mut state,
            EVENT_KIND_ENVIRONMENT_DEGRADE,
            north,
            Vec::new(),
        );
        assert_eq!(region_environment(&state, north).degradation, 0);
        assert_eq!(payload_day(&world_domain::Payload::new(Vec::new())), None);
    }

    #[test]
    fn the_payload_round_trips_its_day() {
        let payload = world_domain::Payload::new(degrade_payload(7, 123_456));
        assert_eq!(payload_day(&payload), Some(123_456));
        assert_eq!(payload.as_bytes()[0], 7);
        assert_eq!(payload.as_bytes().len(), 9);
    }
}
