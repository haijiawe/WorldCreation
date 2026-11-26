//! The stage mood: a war, a disaster or a festival leaves the world in a mood for a few days
//! (CAP-024; the old `StageDirectorEngine` and `stageDirectorLogic`).
//!
//! # What the old engine did, and what survives
//!
//! The old engine subscribed to the event bus, folded war / disaster / festival events into one
//! of three moods (肃杀 *stern*, 压抑 *oppressive*, 欢腾 *festive*), and pushed the result into
//! `setStageAmbiance` for rendering. All of it was a *display* concern, so no causal event was
//! emitted and the mood never entered the world.
//!
//! Here the mood is a fact in [`crate::state::Narrative::events`], which makes it replayable
//! and projectable. The three profiles, their base intensities, their TTLs and the "bad news
//! wins" tie-break are the old numbers verbatim:
//!
//! | mood | lighting | intensity | TTL |
//! |------|----------|-----------|-----|
//! | stern | crimson | 0.9 | 6 days |
//! | oppressive | dark blue | 0.8 | 5 days |
//! | festive | warm gold | 0.7 | 3 days |
//!
//! The old `scaleOf(weight)` mapped a `0..1` magnitude to `[0.6, 1]` for **both** intensity and
//! duration, and the floor was 0.6 on purpose: a small skirmish must still be felt
//! (`0.9 × 0.6 = 0.54` still clears the mood threshold of `0.5`), otherwise the mechanism is
//! blind to small events. [`scale_bp_for`] keeps that floor.
//!
//! # What is deliberately dropped
//!
//! * **no lighting strings in a fact.** The colour lives in [`AmbianceKind::lighting`] as a
//!   constant of the profile, not in the payload. Nothing generated per run enters a fact (see
//!   `docs/05` §9.6, D-NARR-1).
//! * **no subscriber table.** The old engine iterated a group table to subscribe. A kernel
//!   system reads the committed log instead, so "which events matter" is
//!   [`reason_for_kind`] — a pure function over the kinds this world actually emits.
//! * **no stacking.** The old engine refreshed intensity and expiry on a repeat instead of
//!   multiplying them. That is now structural: a fold holds at most one filing per mood.

use world_domain::{
    Cadence, DomainError, EventActor, EventEnvelope, KindId, Payload, SchemaVersion, Stage,
    StateLens, SystemId, SystemMetaDescriptor, Tick,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};

use super::{BP_SCALE, event_matches, half, word4};

/// The fact kind for one mood filing.
pub const EVENT_KIND_AMBIANCE: &str = "stage.ambiance";

/// Frozen payload length: kind(1) + weight(2) + day(4) + expire_day(4) + reason(1) = 12.
pub const AMBIANCE_LEN: usize = 1 + 2 + 4 + 4 + 1;

/// The floor of the magnitude scale: `0.6`, in basis points.
///
/// The old engine picked 0.6 rather than 0 so that a small skirmish still colours the stage.
pub const AMBIANCE_MIN_SCALE_BP: i32 = 6_000;

/// The mood a world event puts the stage in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AmbianceKind {
    /// 肃杀 — a war, a siege, an open revolt. Crimson, strongest, longest.
    Stern = 0,
    /// 压抑 — a disaster, a plague, a famine. Dark blue, long but weaker than steel.
    Oppressive = 1,
    /// 欢腾 — a festival, a champion, a founding. Warm gold, brief.
    Festive = 2,
}

impl AmbianceKind {
    /// Every kind, in wire-code order.
    pub const ALL: [Self; 3] = [Self::Stern, Self::Oppressive, Self::Festive];

    /// The stable wire code. Never reassign an existing number.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Stern => 0,
            Self::Oppressive => 1,
            Self::Festive => 2,
        }
    }

    /// Inverse of [`Self::code`].
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Stern),
            1 => Some(Self::Oppressive),
            2 => Some(Self::Festive),
            _ => None,
        }
    }

    /// The stable text form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stern => "stern",
            Self::Oppressive => "oppressive",
            Self::Festive => "festive",
        }
    }

    /// The base intensity, in basis points (`0.9` / `0.8` / `0.7`).
    #[must_use]
    pub const fn base_intensity_bp(self) -> i32 {
        match self {
            Self::Stern => 9_000,
            Self::Oppressive => 8_000,
            Self::Festive => 7_000,
        }
    }

    /// The base duration, in world days (`6` / `5` / `3`).
    #[must_use]
    pub const fn base_ttl_days(self) -> u32 {
        match self {
            Self::Stern => 6,
            Self::Oppressive => 5,
            Self::Festive => 3,
        }
    }

    /// The colour a renderer should use. A constant of the profile, never of the world.
    #[must_use]
    pub const fn lighting(self) -> &'static str {
        match self {
            Self::Stern => "crimson",
            Self::Oppressive => "dark_blue",
            Self::Festive => "warm_gold",
        }
    }
}

/// Why the stage changed mood. A closed set, so a fact cannot invent a reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AmbianceReason {
    /// A war was declared or fought.
    War = 0,
    /// An uprising or a turf war.
    Unrest = 1,
    /// A disaster struck.
    Disaster = 2,
    /// A plague broke out.
    Plague = 3,
    /// A famine, or its warning.
    Famine = 4,
    /// A festival was held.
    Festival = 5,
    /// A champion was crowned.
    Champion = 6,
    /// A dynasty took power.
    Coronation = 7,
}

impl AmbianceReason {
    /// Every reason, in wire-code order.
    pub const ALL: [Self; 8] = [
        Self::War,
        Self::Unrest,
        Self::Disaster,
        Self::Plague,
        Self::Famine,
        Self::Festival,
        Self::Champion,
        Self::Coronation,
    ];

    /// The stable wire code. Never reassign an existing number.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::War => 0,
            Self::Unrest => 1,
            Self::Disaster => 2,
            Self::Plague => 3,
            Self::Famine => 4,
            Self::Festival => 5,
            Self::Champion => 6,
            Self::Coronation => 7,
        }
    }

    /// Inverse of [`Self::code`].
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::War),
            1 => Some(Self::Unrest),
            2 => Some(Self::Disaster),
            3 => Some(Self::Plague),
            4 => Some(Self::Famine),
            5 => Some(Self::Festival),
            6 => Some(Self::Champion),
            7 => Some(Self::Coronation),
            _ => None,
        }
    }

    /// The stable text form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::War => "war",
            Self::Unrest => "unrest",
            Self::Disaster => "disaster",
            Self::Plague => "plague",
            Self::Famine => "famine",
            Self::Festival => "festival",
            Self::Champion => "champion",
            Self::Coronation => "coronation",
        }
    }

    /// The mood this reason normally puts the stage in.
    #[must_use]
    pub const fn mood(self) -> AmbianceKind {
        match self {
            Self::War | Self::Unrest => AmbianceKind::Stern,
            Self::Disaster | Self::Plague | Self::Famine => AmbianceKind::Oppressive,
            Self::Festival | Self::Champion | Self::Coronation => AmbianceKind::Festive,
        }
    }
}

/// Which reason a committed fact kind implies, if any.
///
/// This replaces the old `STAGE_AMBIANCE_EVENT_GROUPS`: it maps the kinds **this** kernel
/// emits onto the old reasons, instead of listing subscriptions. The old table named event
/// types this project never had (`faction.war`, `war.battle`, `disaster.struck`,
/// `plague.outbreak`, `world.festival`, …); each of those has a real counterpart here.
#[must_use]
pub fn reason_for_kind(kind: &str) -> Option<AmbianceReason> {
    match kind {
        "military.war" | "military.battle" => Some(AmbianceReason::War),
        "underworld.revolt" | "underworld.gang_hit" => Some(AmbianceReason::Unrest),
        "nature.disaster.start" | "nature.weather.extreme" => Some(AmbianceReason::Disaster),
        "nature.plague.start" => Some(AmbianceReason::Plague),
        "law.ration" => Some(AmbianceReason::Famine),
        "culture.festival" | "customs.rite" => Some(AmbianceReason::Festival),
        "sports.champion_crowned" => Some(AmbianceReason::Champion),
        "politics.dynasty_ascended" => Some(AmbianceReason::Coronation),
        _ => None,
    }
}

/// The mood a committed fact kind implies, honouring the old heavenfall reclassification.
///
/// A meteor or a volcano is a heaven-sent omen — awe and fear — and colours *stern*; an
/// earthquake or a flood is the weariness of the season and colours *oppressive*. The old
/// engine did this by sniffing a `disasterType` string; here `nature.disaster.start` is the
/// omen channel and `nature.weather.extreme` is the seasonal one, so the distinction rides on
/// the kind itself.
#[must_use]
pub fn ambiance_kind_for_event(kind: &str) -> Option<AmbianceKind> {
    let reason = reason_for_kind(kind)?;
    if reason == AmbianceReason::Disaster && kind == "nature.disaster.start" {
        return Some(AmbianceKind::Stern);
    }
    Some(reason.mood())
}

/// The magnitude scale for a `0..=BP_SCALE` weight, in basis points, floored at
/// [`AMBIANCE_MIN_SCALE_BP`].
#[must_use]
pub fn scale_bp_for(weight_bp: u16) -> i32 {
    let weight = i32::from(weight_bp).clamp(0, BP_SCALE);
    AMBIANCE_MIN_SCALE_BP + (BP_SCALE - AMBIANCE_MIN_SCALE_BP) * weight / BP_SCALE
}

/// The intensity a mood shows at a given magnitude, in basis points.
#[must_use]
pub fn intensity_bp_for(kind: AmbianceKind, weight_bp: u16) -> i32 {
    kind.base_intensity_bp() * scale_bp_for(weight_bp) / BP_SCALE
}

/// How many days a mood lasts at a given magnitude.
///
/// Never zero, and never more than the profile's base: a mood that expires on the day it is
/// filed would be unfalsifiable, and a mood that outlives its profile is not the profile.
#[must_use]
pub fn ttl_days_for(kind: AmbianceKind, weight_bp: u16) -> u32 {
    let base = kind.base_ttl_days();
    if base <= 1 {
        return base;
    }
    let span = i32::try_from(base - 1).unwrap_or(0);
    let extra = span * scale_bp_for(weight_bp) / BP_SCALE;
    1 + u32::try_from(extra).unwrap_or(0)
}

/// One mood filing: the stage was in `kind` on `day`, because of `reason`, until `expire_day`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AmbianceFact {
    /// Which mood.
    pub kind: AmbianceKind,
    /// The magnitude it was filed at, `0..=BP_SCALE`.
    pub weight_bp: u16,
    /// The first day it applies to.
    pub day: u32,
    /// The first day it no longer applies to (exclusive).
    pub expire_day: u32,
    /// What put the stage in this mood.
    pub reason: AmbianceReason,
}

impl AmbianceFact {
    /// Creates a fact, deriving the expiry from the profile and the magnitude.
    #[must_use]
    pub fn new(kind: AmbianceKind, weight_bp: u16, day: u32, reason: AmbianceReason) -> Self {
        let weight = weight_bp.min(u16::try_from(BP_SCALE).unwrap_or(u16::MAX));
        Self {
            kind,
            weight_bp: weight,
            day,
            expire_day: day.saturating_add(ttl_days_for(kind, weight)),
            reason,
        }
    }

    /// Whether the mood still applies on `day`.
    #[must_use]
    pub const fn covers(&self, day: u32) -> bool {
        self.day <= day && day < self.expire_day
    }

    /// The intensity this filing shows, in basis points.
    #[must_use]
    pub fn intensity_bp(&self) -> i32 {
        intensity_bp_for(self.kind, self.weight_bp)
    }

    /// The frozen payload bytes.
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(AMBIANCE_LEN);
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.weight_bp.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.extend_from_slice(&self.expire_day.to_le_bytes());
        payload.push(self.reason.code());
        payload
    }

    /// Decodes a fact from a committed event, or `None` when the event is not one.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_AMBIANCE, AMBIANCE_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let kind = AmbianceKind::from_code(payload[0])?;
        let weight_bp = u16::from_le_bytes(half(payload, 1));
        if i32::from(weight_bp) > BP_SCALE {
            return None;
        }
        let day = u32::from_le_bytes(word4(payload, 3));
        let expire_day = u32::from_le_bytes(word4(payload, 7));
        if expire_day <= day {
            return None;
        }
        let reason = AmbianceReason::from_code(payload[11])?;
        Some(Self {
            kind,
            weight_bp,
            day,
            expire_day,
            reason,
        })
    }
}

/// The kind qualification for the ambiance fact.
///
/// # Errors
///
/// Returns [`DomainError`] when [`EVENT_KIND_AMBIANCE`] is not a valid kind literal.
pub fn ambiance_kind() -> Result<KindId, DomainError> {
    KindId::new(EVENT_KIND_AMBIANCE)
}

/// The folded mood history: at most one filing per mood, newest filing kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AmbianceLedger {
    facts: Vec<AmbianceFact>,
}

impl AmbianceLedger {
    /// All filings the ledger holds, in mood-code order.
    #[must_use]
    pub fn facts(&self) -> &[AmbianceFact] {
        &self.facts
    }

    /// How many filings the ledger holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.facts.len()
    }

    /// Whether the ledger is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.facts.is_empty()
    }

    /// The mood showing on `day`, by "strongest intensity, then bad news first".
    ///
    /// The tie-break is [`AmbianceKind::code`]'s ascending order, which is exactly the old
    /// `AMBIANCE_KIND_ORDER = ["肃杀", "压抑", "欢腾"]`: when two moods are equally strong the
    /// worse one wins, so a world at war never looks festive.
    #[must_use]
    pub fn active(&self, day: u32) -> Option<&AmbianceFact> {
        self.facts
            .iter()
            .filter(|fact| fact.covers(day))
            .max_by(|left, right| {
                left.intensity_bp()
                    .cmp(&right.intensity_bp())
                    .then_with(|| right.kind.code().cmp(&left.kind.code()))
                    .then_with(|| right.day.cmp(&left.day))
            })
    }

    /// Files a mood. Filing the same kind again **replaces** the earlier filing rather than
    /// stacking: the old note "同气氛重复触发只刷新强度与到期日，不叠加成倍率" is now
    /// structural, because this fold holds one filing per mood.
    pub fn file(&mut self, fact: AmbianceFact) {
        if let Some(slot) = self
            .facts
            .iter_mut()
            .find(|existing| existing.kind == fact.kind)
        {
            *slot = fact;
            return;
        }
        self.facts.push(fact);
        self.facts.sort_by_key(|fact| fact.kind.code());
    }

    /// The newest filing of `kind`, if any.
    #[must_use]
    pub fn filing(&self, kind: AmbianceKind) -> Option<&AmbianceFact> {
        self.facts.iter().find(|fact| fact.kind == kind)
    }

    /// Whether a filing for `day` of `kind` already exists.
    #[must_use]
    pub fn filed_on(&self, kind: AmbianceKind, day: u32) -> bool {
        self.facts
            .iter()
            .any(|fact| fact.kind == kind && fact.day == day)
    }

    /// Folds [`crate::state::Narrative::events`] at `now`.
    #[must_use]
    pub fn fold(state: &WorldState, now: Tick) -> Self {
        let day = crate::culture::day_of(state, now);
        let floor = day.saturating_sub(super::AMBIANCE_WINDOW_DAYS);
        let mut ledger = Self::default();
        for event in &state.narrative.events {
            let Some(fact) = AmbianceFact::from_event(event) else {
                continue;
            };
            if fact.day < floor {
                continue;
            }
            ledger.file(fact);
        }
        ledger
    }
}

/// The stage system: files one mood fact per local day (CAP-024).
pub const SYSTEM_ID: SystemId = SystemId::new(35);

/// Cadence: the old engine reacted to events as they arrived, so this runs every tick and
/// only *writes* on a day boundary.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// What the stage system declares it reads and writes.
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

/// The system that turns committed events into staged moods.
#[derive(Debug, Default)]
pub struct StageSystem;

impl StageSystem {
    /// Creates the system.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl System for StageSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let days_per_year = crate::culture::days_per_year(cx.state);
        if days_per_year == 0 {
            return Ok(());
        }
        // A mood is filed once per local day. The day boundary is the only moment the window's
        // expiry can change, so checking on every tick would re-file the same fact 24 times and
        // inflate the log for no new information.
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }
        let Some(subject) = crate::politics::world_subject(cx.state) else {
            return Ok(());
        };
        let day = crate::culture::day_of(cx.state, now);
        let kind = match ambiance_kind() {
            Ok(kind) => kind,
            Err(source) => {
                return Err(SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: source.to_string(),
                });
            }
        };
        let ledger = AmbianceLedger::fold(cx.state, now);
        // The strongest event of the **previous** local day decides today's mood. Yesterday,
        // not today: the day's events are still arriving when the boundary is crossed, and a
        // mood filed before the last battle of the day lands would be a guess.
        let previous = day.saturating_sub(1);
        let ticks_per_day = crate::culture::ticks_per_day(cx.state).max(1);
        let floor = now.get().saturating_sub(ticks_per_day);
        let mut best: Option<AmbianceFact> = None;
        for event in &cx.state.narrative.events {
            if event.tick().get() < floor || event.tick() >= now {
                continue;
            }
            let Some(reason) = reason_for_kind(event.kind().as_str()) else {
                continue;
            };
            let Some(mood) = ambiance_kind_for_event(event.kind().as_str()) else {
                continue;
            };
            // The magnitude comes from the event's own size when it reports one. A payload this
            // module cannot read is not a failure: the mood is still worth filing at full
            // magnitude, and a guessed number would be worse than the default.
            let weight_bp = weight_of(event).unwrap_or(u16::try_from(BP_SCALE).unwrap_or(0));
            let fact = AmbianceFact::new(mood, weight_bp, previous, reason);
            let replace = match &best {
                None => true,
                Some(current) => {
                    fact.intensity_bp() > current.intensity_bp()
                        || (fact.intensity_bp() == current.intensity_bp()
                            && fact.kind.code() < current.kind.code())
                }
            };
            if replace {
                best = Some(fact);
            }
        }
        let Some(fact) = best else {
            return Ok(());
        };
        // A filing for this mood on this day is not filed twice.
        if ledger.filed_on(fact.kind, fact.day) {
            return Ok(());
        }
        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), subject)
                .with_payload(Payload::new(fact.to_payload())),
        });
        Ok(())
    }
}

/// The magnitude an event reports about itself, in basis points, when it reports one.
///
/// Two shapes are read and both are honest: a casualty count (`military.battle`, whose last
/// payload byte is `casualties`) and a severity byte (`nature.disaster.start`,
/// `nature.plague.start`). Anything else falls back to the default magnitude.
#[must_use]
fn weight_of(event: &EventEnvelope) -> Option<u16> {
    let payload = event.payload().as_bytes();
    match event.kind().as_str() {
        "military.battle" => {
            if payload.len() < crate::military::BATTLE_LEN {
                return None;
            }
            Some(scale_hint(
                u32::from(payload[crate::military::BATTLE_LEN - 1]),
                8,
            ))
        }
        "nature.disaster.start" | "nature.plague.start" => Some(scale_hint(
            u32::from(payload.last().copied().unwrap_or(0)),
            5,
        )),
        _ => None,
    }
}

/// Maps a small count onto the `0..=BP_SCALE` magnitude scale.
fn scale_hint(value: u32, full_at: u32) -> u16 {
    let bound = full_at.max(1);
    let clamped = value.min(bound);
    let scale = u32::try_from(BP_SCALE).unwrap_or(10_000);
    u16::try_from(clamped.saturating_mul(scale) / bound).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{EntityId, EventEnvelope, EventId, EventSequence, WorldId};

    fn envelope(kind: &str, tick: u64, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new("evt_1").expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::new(tick),
            EventSequence::new(1),
            KindId::new(kind).expect("valid kind"),
            EventActor::System(SYSTEM_ID),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(world_domain::EntityKind::Region, counter).expect("valid region id")
    }

    #[test]
    fn the_three_profiles_are_the_old_numbers() {
        assert_eq!(AmbianceKind::Stern.base_intensity_bp(), 9_000);
        assert_eq!(AmbianceKind::Stern.base_ttl_days(), 6);
        assert_eq!(AmbianceKind::Oppressive.base_intensity_bp(), 8_000);
        assert_eq!(AmbianceKind::Oppressive.base_ttl_days(), 5);
        assert_eq!(AmbianceKind::Festive.base_intensity_bp(), 7_000);
        assert_eq!(AmbianceKind::Festive.base_ttl_days(), 3);
        assert_eq!(AmbianceKind::Stern.lighting(), "crimson");
        assert_eq!(AmbianceKind::Oppressive.lighting(), "dark_blue");
        assert_eq!(AmbianceKind::Festive.lighting(), "warm_gold");
    }

    #[test]
    fn the_codes_round_trip_and_the_sets_are_exhaustive() {
        for kind in AmbianceKind::ALL {
            assert_eq!(AmbianceKind::from_code(kind.code()), Some(kind));
            assert!(!kind.as_str().is_empty());
        }
        for reason in AmbianceReason::ALL {
            assert_eq!(AmbianceReason::from_code(reason.code()), Some(reason));
            assert!(!reason.as_str().is_empty());
        }
        assert_eq!(AmbianceKind::from_code(3), None);
        assert_eq!(AmbianceReason::from_code(8), None);
    }

    #[test]
    fn the_scale_never_falls_below_its_floor_and_never_exceeds_one() {
        assert_eq!(scale_bp_for(0), AMBIANCE_MIN_SCALE_BP);
        assert_eq!(scale_bp_for(u16::try_from(BP_SCALE).unwrap_or(0)), BP_SCALE);
        assert_eq!(scale_bp_for(u16::MAX), BP_SCALE);
        // The old note: stern at zero magnitude is 0.9 x 0.6 = 0.54, still above the 0.5
        // threshold that decides whether a mood is visible at all.
        assert_eq!(
            intensity_bp_for(AmbianceKind::Stern, 0),
            9_000 * AMBIANCE_MIN_SCALE_BP / BP_SCALE
        );
        assert!(intensity_bp_for(AmbianceKind::Stern, 0) > 5_000);
    }

    #[test]
    fn a_mood_never_expires_on_the_day_it_is_filed() {
        for kind in AmbianceKind::ALL {
            let fact = AmbianceFact::new(kind, 0, 0, AmbianceReason::War);
            assert!(fact.expire_day > fact.day);
            assert!(fact.covers(0));
            assert!(!fact.covers(fact.expire_day));
            let full = AmbianceFact::new(
                kind,
                u16::try_from(BP_SCALE).unwrap_or(0),
                0,
                AmbianceReason::War,
            );
            assert_eq!(
                full.expire_day - full.day,
                kind.base_ttl_days(),
                "a full-magnitude filing must last exactly its profile's TTL"
            );
        }
    }

    #[test]
    fn a_fact_round_trips_through_its_payload_and_refuses_bad_bytes() {
        let fact = AmbianceFact::new(AmbianceKind::Festive, 2_500, 40, AmbianceReason::Festival);
        let event = envelope(EVENT_KIND_AMBIANCE, 0, region(1), fact.to_payload());
        assert_eq!(AmbianceFact::from_event(&event), Some(fact));
        assert_eq!(
            fact.to_payload().len(),
            AMBIANCE_LEN,
            "the payload length is frozen"
        );

        // Wrong kind, wrong length, unknown codes and a non-advancing expiry are all refused.
        let wrong_kind = envelope("stage.other", 0, region(1), fact.to_payload());
        assert_eq!(AmbianceFact::from_event(&wrong_kind), None);
        let short = envelope(EVENT_KIND_AMBIANCE, 0, region(1), vec![0; AMBIANCE_LEN - 1]);
        assert_eq!(AmbianceFact::from_event(&short), None);

        let mut bytes = fact.to_payload();
        bytes[0] = 9;
        assert_eq!(
            AmbianceFact::from_event(&envelope(EVENT_KIND_AMBIANCE, 0, region(1), bytes)),
            None
        );

        let mut bad_expiry = fact.to_payload();
        bad_expiry[7..11].copy_from_slice(&fact.day.to_le_bytes());
        assert_eq!(
            AmbianceFact::from_event(&envelope(EVENT_KIND_AMBIANCE, 0, region(1), bad_expiry)),
            None
        );
    }

    #[test]
    fn the_tie_break_prefers_the_bad_news() {
        let day = 365;
        // Two facts of *different* profiles are only equal when the weaker mood is filed at a
        // higher magnitude, so the tie is built rather than asserted: stern at 0 is
        // 9_000 x 0.6 = 5_400, and oppressive reaches the same 5_400 at weight 1_875 because
        // 8_000 x 0.675 = 5_400. If either profile number moves, this test stops tying and
        // says so instead of silently passing.
        let stern = AmbianceFact::new(AmbianceKind::Stern, 0, day, AmbianceReason::War);
        let oppressive =
            AmbianceFact::new(AmbianceKind::Oppressive, 1_875, day, AmbianceReason::Famine);
        assert_eq!(stern.intensity_bp(), 5_400);
        assert_eq!(oppressive.intensity_bp(), 5_400);
        assert_eq!(stern.intensity_bp(), oppressive.intensity_bp());

        let mut ledger = AmbianceLedger::default();
        ledger.file(oppressive);
        ledger.file(stern);
        // On a tie the lower code wins, which is the old `AMBIANCE_KIND_ORDER`: stern (0)
        // beats oppressive (1) regardless of which was filed last.
        assert_eq!(
            ledger.active(day).map(|fact| fact.kind),
            Some(AmbianceKind::Stern)
        );
        let mut only_oppressive = AmbianceLedger::default();
        only_oppressive.file(oppressive);
        assert_eq!(
            only_oppressive.active(day).map(|fact| fact.kind),
            Some(AmbianceKind::Oppressive)
        );
        // A stronger mood still wins on intensity, not on code order.
        let mut mixed = AmbianceLedger::default();
        mixed.file(AmbianceFact::new(
            AmbianceKind::Festive,
            u16::try_from(BP_SCALE).unwrap_or(0),
            day,
            AmbianceReason::Festival,
        ));
        mixed.file(stern);
        assert_eq!(
            mixed.active(day).map(|fact| fact.kind),
            Some(AmbianceKind::Festive),
            "7_000 x 1.0 beats 9_000 x 0.6"
        );
    }

    #[test]
    fn a_mood_does_not_stack_when_it_fires_again() {
        let mut ledger = AmbianceLedger::default();
        let first = AmbianceFact::new(AmbianceKind::Stern, 1_000, 10, AmbianceReason::War);
        ledger.file(first);
        let second = AmbianceFact::new(AmbianceKind::Stern, 9_000, 20, AmbianceReason::War);
        ledger.file(second);
        assert_eq!(ledger.len(), 1, "one filing per mood, never a stack");
        assert_eq!(ledger.filing(AmbianceKind::Stern), Some(&second));
        // 9_000 is the *magnitude*, not the intensity: the intensity is the profile's 0.9
        // scaled by `scale_bp_for(9_000)` = 9_600, so 8_640. The point of the assertion is
        // that it equals one filing rather than the sum of two.
        assert_eq!(second.intensity_bp(), 8_640);
        assert_eq!(
            ledger.active(20).map(|fact| fact.intensity_bp()),
            Some(second.intensity_bp()),
            "a re-filing refreshes, it does not add"
        );
        assert!(
            ledger.active(20).map(|fact| fact.intensity_bp())
                < Some(first.intensity_bp() + second.intensity_bp())
        );
    }

    #[test]
    fn the_expiry_is_observed_so_the_stage_returns_to_its_base() {
        let fact = AmbianceFact::new(AmbianceKind::Festive, 0, 3, AmbianceReason::Festival);
        let mut ledger = AmbianceLedger::default();
        ledger.file(fact);
        assert!(ledger.active(3).is_some());
        assert!(ledger.active(fact.expire_day).is_none(), "a mood must退场");
    }

    #[test]
    fn the_kind_table_is_the_only_thing_that_decides_what_colours_the_stage() {
        assert_eq!(reason_for_kind("military.war"), Some(AmbianceReason::War));
        assert_eq!(
            reason_for_kind("military.battle"),
            Some(AmbianceReason::War)
        );
        assert_eq!(reason_for_kind("military.peace"), None);
        assert_eq!(
            ambiance_kind_for_event("nature.disaster.start"),
            Some(AmbianceKind::Stern),
            "heavenfall is an omen, not the weariness of a season"
        );
        assert_eq!(
            ambiance_kind_for_event("nature.weather.extreme"),
            Some(AmbianceKind::Oppressive)
        );
        assert_eq!(
            ambiance_kind_for_event("politics.dynasty_ascended"),
            Some(AmbianceKind::Festive)
        );
        assert_eq!(ambiance_kind_for_event("being.born"), None);
    }

    #[test]
    fn the_system_declares_the_one_lens_it_writes() {
        let writes = META.writes;
        assert_eq!(writes, &[StateLens::Narrative]);
        assert_eq!(META.stage, Stage::ResolveDomains);
        assert_eq!(META.id.get(), 35);
    }

    fn run_once(state: &mut WorldState, system: &StageSystem) -> ChangeSet {
        let tick = state.meta.tick;
        let out = {
            let cx = SystemContext {
                state,
                tick,
                rng: crate::system::RngScope::new(state.meta.world_seed, META.id, tick),
                events: &[],
            };
            let mut changes = ChangeSet::default();
            system.run(&cx, &mut changes).expect("run");
            changes
        };
        crate::applier::apply(
            state,
            &out,
            &crate::applier::ApplyContext::new(tick, META.id, Stage::ResolveDomains),
        )
        .expect("apply");
        state.meta.tick = tick.next();
        out
    }

    fn stage_world() -> WorldState {
        let mut state = WorldState::default();
        let id = region(1);
        state.physical.regions.insert(
            id,
            crate::state::Region {
                id,
                name: "home".to_string(),
                climate_code: 3,
                food_capacity: world_domain::Grams::new(1_000),
                x: 0,
                y: 0,
            },
        );
        state
    }

    #[test]
    fn a_world_without_regions_files_no_mood() {
        let mut state = WorldState::default();
        let system = StageSystem::new();
        let out = run_once(&mut state, &system);
        assert!(out.is_empty(), "a regionless world is inert, not broken");
    }

    #[test]
    fn a_regioned_but_quiet_world_files_no_mood() {
        let mut state = stage_world();
        let system = StageSystem::new();
        let out = run_once(&mut state, &system);
        assert!(out.is_empty(), "a quiet world has nothing to colour");
    }

    #[test]
    fn a_war_yesterday_colours_the_stage_today_once_and_only_once() {
        let mut state = stage_world();
        // Put a war fact on the day before the first day boundary.
        let day = crate::culture::ticks_per_day(&state).max(1);
        let battle = envelope(
            "military.war",
            0,
            region(1),
            vec![0; crate::military::WAR_LEN],
        );
        let _ = battle;
        // A declaration is enough: `military.war` colours the stage without a battle payload.
        state.narrative.events.push(envelope(
            "military.war",
            0,
            region(1),
            vec![0; crate::military::WAR_LEN],
        ));
        state.narrative.next_sequence = world_domain::EventSequence::new(2);
        let system = StageSystem::new();
        // Run to the first day boundary (tick `day`), where the previous local day is 0.
        let mut filed = 0;
        for _ in 0..=day {
            let out = run_once(&mut state, &system);
            filed += out
                .iter()
                .filter(|mutation| {
                    matches!(mutation, Mutation::AppendEvent { draft } if draft.kind.as_str() == EVENT_KIND_AMBIANCE)
                })
                .count();
        }
        assert_eq!(filed, 1, "one filing a day, not one a tick");
        let ledger = AmbianceLedger::fold(&state, state.meta.tick);
        assert_eq!(ledger.len(), 1, "the fold sees exactly the one fact");
        assert_eq!(
            ledger.facts()[0].kind,
            AmbianceKind::Stern,
            "a war colours the stage stern"
        );
    }
}
