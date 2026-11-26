//! The fate-anchor schedule: which being gets a story-level turning point, and when its grace
//! runs out (CAP-024; the old `fateAnchorService`).
//!
//! # What the old service did
//!
//! It ran **once per world year**, not once per tick, and it kept its bookkeeping in a store
//! (`fateAnchorsResolved`) rather than in the world. Each due anchor rolled
//! `effectiveAnchorProbability`; a miss did **not** burn it — the anchor stayed inside its
//! `ANCHOR_GRACE_YEARS = 3` grace and rolled again next year; a hit was recorded as resolved,
//! as was an expiry, so nothing fired twice.
//!
//! # How it works here
//!
//! The schedule is [data](#AnchorLedger) derived from three facts in the log:
//!
//! * `fate.anchor_due` — an anchor was selected for a being on a day, with a grace deadline;
//! * `fate.anchor_resolved` — the anchor was paid off (the world changed around it);
//! * `fate.anchor_missed` — the grace ran out and the anchor will never fire.
//!
//! Because selection, payoff and expiry are all facts, the ledger is a pure fold and the
//! system that writes them is idempotent: it can run on every tick and still file each
//! anchor exactly once, because the fold already knows what was filed.
//!
//! The one thing that is genuinely new, and the reason this is a kernel system rather than a
//! service, is the **consumer**: [`crate::cognition::anchor_for`] lets a settled anchor
//! override a being's instinct on the tick it applies to. The old service filed anchors into a
//! text generator; here an anchor is a thing a being *does*.
//!
//! # What is dropped
//!
//! The old `classifyFateAnchor` mapped a hit onto one of four consequence classes and then
//! reached into whatever engine owned the fact. Here the classification survives as
//! [`AnchorCause`], and the consequence is the anchor's [`FateAnchor`] kind, which the
//! cognition layer already knows how to turn into an intent. A `conflict` anchor that used to
//! subtract trust from a pair of factions is, here, a [`AnchorCause::Conflict`] on a being:
//! the trust bookkeeping lives in `crate::politics::diplomacy` and is not this layer's to
//! touch.

use world_domain::{
    Cadence, DomainError, EntityId, EventActor, EventEnvelope, KindId, Payload, SchemaVersion,
    Stage, StateLens, SystemId, SystemMetaDescriptor, Tick,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::cognition::{AnchorKind, FateAnchor};
use crate::error::SystemError;
use crate::system::{System, SystemContext};

use super::{BP_SCALE, id_at, word4};

/// The fact kind for "an anchor was selected for a being".
pub const EVENT_KIND_ANCHOR_DUE: &str = "fate.anchor_due";

/// The fact kind for "the anchor was paid off".
pub const EVENT_KIND_ANCHOR_RESOLVED: &str = "fate.anchor_resolved";

/// The fact kind for "the grace ran out; this anchor will never fire".
pub const EVENT_KIND_ANCHOR_MISSED: &str = "fate.anchor_missed";

/// `fate.anchor_due` payload: subject(16) + kind(1) + cause(1) + day(4) + due_day(4)
/// + grace_day(4) = 30 bytes.
pub const ANCHOR_DUE_LEN: usize = 16 + 1 + 1 + 4 + 4 + 4;

/// `fate.anchor_resolved` / `fate.anchor_missed` payload: subject(16) + kind(1)
/// + resolved_day(4) = 21 bytes.
pub const ANCHOR_OUTCOME_LEN: usize = 16 + 1 + 4;

/// How many years a missed anchor is allowed to keep rolling.
///
/// The old `ANCHOR_GRACE_YEARS = 3`: a story beat that has not landed in three years is not
/// late, it is cancelled. Expiry is a fact, not a silence, so a reader can tell "this never
/// happened" from "this was never offered".
pub const ANCHOR_GRACE_YEARS: u32 = 3;

/// The base chance an anchor becomes due in a given year, in basis points.
///
/// The old service called it `effectiveAnchorProbability`; here it is a constant, because a
/// probability that depends on a hidden store cannot be replayed.
pub const ANCHOR_PROBABILITY_BP: i32 = 2_500;

/// What kind of world change an anchor is waiting for (the old `classifyFateAnchor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AnchorCause {
    /// A disaster the being survives.
    Disaster = 0,
    /// A plague that reaches its door.
    Plague = 1,
    /// A move it did not choose.
    Migration = 2,
    /// A quarrel, a war, a feud.
    Conflict = 3,
    /// A quiet year that still changed everything.
    Turning = 4,
}

impl AnchorCause {
    /// Every cause, in wire-code order.
    pub const ALL: [Self; 5] = [
        Self::Disaster,
        Self::Plague,
        Self::Migration,
        Self::Conflict,
        Self::Turning,
    ];

    /// The stable wire code. Never reassign an existing number.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Disaster => 0,
            Self::Plague => 1,
            Self::Migration => 2,
            Self::Conflict => 3,
            Self::Turning => 4,
        }
    }

    /// Inverse of [`Self::code`].
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Disaster),
            1 => Some(Self::Plague),
            2 => Some(Self::Migration),
            3 => Some(Self::Conflict),
            4 => Some(Self::Turning),
            _ => None,
        }
    }

    /// The stable text form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disaster => "disaster",
            Self::Plague => "plague",
            Self::Migration => "migration",
            Self::Conflict => "conflict",
            Self::Turning => "turning",
        }
    }

    /// The story beat this cause makes. The mapping is a product decision: a disaster makes a
    /// doom anchor, a migration or a quarrel makes a turning point, and a quiet turning makes
    /// a rise — the being walked out of it better than it walked in.
    #[must_use]
    pub const fn anchor_kind(self) -> AnchorKind {
        match self {
            Self::Disaster | Self::Plague => AnchorKind::Doom,
            Self::Migration | Self::Conflict => AnchorKind::TurningPoint,
            Self::Turning => AnchorKind::Rise,
        }
    }

    /// The stable label an anchor of this cause carries.
    ///
    /// The label is `&'static str` because [`FateAnchor`] interns it: a label is a *name of a
    /// kind of moment*, not prose. The prose lives in the narrative side channel.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Disaster => "the year the sky fell",
            Self::Plague => "the plague summer",
            Self::Migration => "the road out",
            Self::Conflict => "the quarrel that split it",
            Self::Turning => "the year it changed",
        }
    }
}

/// How many days the annual roll spans, as `days_per_year`'s fallback.
///
/// Deliberately a fallback only: [`AnchorLedger::fold`] reads the real year length from the
/// calendar. It exists so the pure functions stay callable without a state.
pub const FALLBACK_DAYS_PER_YEAR: u32 = 360;

/// The probability an anchor becomes due, given how many years of grace are left.
///
/// A being in its third year of grace is *more* likely to fire, not less: the old service
/// kept a missed anchor alive precisely so the chance accumulates. This is the smallest
/// honest version of that — with one year left the chance doubles.
#[must_use]
pub fn effective_probability_bp(grace_years_left: u32) -> i32 {
    let base = ANCHOR_PROBABILITY_BP;
    if grace_years_left >= ANCHOR_GRACE_YEARS {
        return base;
    }
    let boost = i32::try_from(ANCHOR_GRACE_YEARS - grace_years_left).unwrap_or(0);
    (base + base * boost / i32::try_from(ANCHOR_GRACE_YEARS).unwrap_or(1)).min(BP_SCALE)
}

/// Whether an anchor due on `due_day` is still inside its grace on `day`.
#[must_use]
pub const fn is_due(due_day: u32, grace_day: u32, day: u32) -> bool {
    day >= due_day && day < grace_day
}

/// Whether the grace has run out.
#[must_use]
pub const fn is_expired(grace_day: u32, day: u32) -> bool {
    day >= grace_day
}

/// An anchor the log says is waiting for its moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorRecord {
    /// Whose story this is.
    pub subject: EntityId,
    /// The story beat.
    pub kind: AnchorKind,
    /// What the beat is waiting for.
    pub cause: AnchorCause,
    /// The day it was selected.
    pub day: u32,
    /// The first day it may fire.
    pub due_day: u32,
    /// The first day it can no longer fire.
    pub grace_day: u32,
    /// Whether the world paid it off.
    pub resolved: bool,
    /// Whether the grace ran out first.
    pub missed: bool,
}

impl AnchorRecord {
    /// Creates a pending record, deriving the windows from the day and the calendar.
    #[must_use]
    pub fn new(subject: EntityId, cause: AnchorCause, day: u32, days_per_year: u32) -> Self {
        let year = days_per_year.max(1);
        Self {
            subject,
            kind: cause.anchor_kind(),
            cause,
            day,
            // Due the following year: the moment has to be *ahead* of the being, otherwise the
            // anchor is a description of the present rather than a turn in the story.
            due_day: day.saturating_add(year),
            grace_day: day.saturating_add(year.saturating_mul(ANCHOR_GRACE_YEARS)),
            resolved: false,
            missed: false,
        }
    }

    /// Whether this record may fire on `day`.
    #[must_use]
    pub const fn fires_on(&self, day: u32) -> bool {
        !self.resolved && !self.missed && is_due(self.due_day, self.grace_day, day)
    }

    /// Whether the grace ran out by `day` without a resolution.
    ///
    /// A record already marked `missed` is settled: the expiry fact is in the log, and asking
    /// again would re-file it on every tick for the rest of the window.
    #[must_use]
    pub const fn lapsed_on(&self, day: u32) -> bool {
        !self.resolved && !self.missed && is_expired(self.grace_day, day)
    }

    /// How many years of grace are left on `day`.
    #[must_use]
    pub fn years_left(&self, day: u32, days_per_year: u32) -> u32 {
        let year = days_per_year.max(1);
        self.grace_day
            .saturating_sub(day.max(self.day))
            .div_euclid(year)
    }

    /// The anchor as the cognition layer wants it.
    #[must_use]
    pub const fn as_anchor(&self) -> FateAnchor {
        FateAnchor::new(self.subject, self.kind, self.cause.label())
    }
}

/// The folded anchor schedule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnchorLedger {
    records: Vec<AnchorRecord>,
}

impl AnchorLedger {
    /// Every record the log holds, oldest first.
    #[must_use]
    pub fn records(&self) -> &[AnchorRecord] {
        &self.records
    }

    /// How many records the log holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether the ledger is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// The record for `subject` whose grace is still open, newest first.
    #[must_use]
    pub fn open_for(&self, subject: EntityId) -> Option<&AnchorRecord> {
        self.records
            .iter()
            .rev()
            .find(|record| record.subject == subject && !record.resolved && !record.missed)
    }

    /// Records that may fire on `day`.
    #[must_use]
    pub fn fireable_on(&self, day: u32) -> Vec<&AnchorRecord> {
        self.records
            .iter()
            .filter(|record| record.fires_on(day))
            .collect()
    }

    /// Records whose grace has run out by `day`.
    #[must_use]
    pub fn lapsed_on(&self, day: u32) -> Vec<&AnchorRecord> {
        self.records
            .iter()
            .filter(|record| record.lapsed_on(day))
            .collect()
    }

    /// Whether an anchor of `cause` was ever filed for `subject` since `day`.
    #[must_use]
    pub fn filed_for(&self, subject: EntityId, cause: AnchorCause, day: u32) -> bool {
        self.records
            .iter()
            .any(|record| record.subject == subject && record.cause == cause && record.day >= day)
    }

    /// Registers a record; a record already in the ledger is not duplicated.
    pub fn register(&mut self, record: AnchorRecord) {
        if self.records.iter().any(|existing| {
            existing.subject == record.subject
                && existing.cause == record.cause
                && existing.day == record.day
        }) {
            return;
        }
        self.records.push(record);
    }

    /// Marks `subject`'s open record as resolved.
    pub fn resolve(&mut self, subject: EntityId) {
        if let Some(record) = self
            .records
            .iter_mut()
            .rev()
            .find(|record| record.subject == subject && !record.resolved && !record.missed)
        {
            record.resolved = true;
        }
    }

    /// Marks `subject`'s open record as missed.
    pub fn miss(&mut self, subject: EntityId) {
        if let Some(record) = self
            .records
            .iter_mut()
            .rev()
            .find(|record| record.subject == subject && !record.resolved && !record.missed)
        {
            record.missed = true;
        }
    }

    /// Folds the log at `now`.
    #[must_use]
    pub fn fold(state: &crate::state::WorldState, now: Tick) -> Self {
        let today = crate::culture::day_of(state, now);
        let floor = today.saturating_sub(super::ANCHOR_WINDOW_DAYS);
        let mut ledger = Self::default();
        for event in &state.narrative.events {
            match AnchorFact::from_event(event) {
                Some(AnchorFact::Due(record)) if record.day >= floor => ledger.register(record),
                Some(AnchorFact::Resolved { subject, day }) if day >= floor => {
                    ledger.resolve(subject)
                }
                Some(AnchorFact::Missed { subject, day }) if day >= floor => ledger.miss(subject),
                _ => {}
            }
        }
        ledger
    }
}

/// A decoded anchor fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorFact {
    /// An anchor was selected.
    Due(AnchorRecord),
    /// The anchor was paid off.
    Resolved {
        /// Whose story.
        subject: EntityId,
        /// When it paid off.
        day: u32,
    },
    /// The grace ran out.
    Missed {
        /// Whose story.
        subject: EntityId,
        /// When the grace ran out.
        day: u32,
    },
}

impl AnchorFact {
    /// Decodes a fact out of a committed event.
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        let kind = event.kind().as_str();
        let payload = event.payload().as_bytes();
        if kind == EVENT_KIND_ANCHOR_DUE {
            if payload.len() != ANCHOR_DUE_LEN {
                return None;
            }
            let subject = id_at(payload, 0)?;
            let kind = AnchorKind::from_code(payload[16])?;
            let cause = AnchorCause::from_code(payload[17])?;
            let day = u32::from_le_bytes(word4(payload, 18));
            let due_day = u32::from_le_bytes(word4(payload, 22));
            let grace_day = u32::from_le_bytes(word4(payload, 26));
            if due_day <= day || grace_day <= due_day {
                return None;
            }
            return Some(Self::Due(AnchorRecord {
                subject,
                kind,
                cause,
                day,
                due_day,
                grace_day,
                resolved: false,
                missed: false,
            }));
        }
        if kind == EVENT_KIND_ANCHOR_RESOLVED || kind == EVENT_KIND_ANCHOR_MISSED {
            if payload.len() != ANCHOR_OUTCOME_LEN {
                return None;
            }
            let subject = id_at(payload, 0)?;
            // The kind byte is checked for validity even though the record already carries it:
            // a fact whose beat cannot be decoded is a fact from a future schema.
            AnchorKind::from_code(payload[16])?;
            let day = u32::from_le_bytes(word4(payload, 17));
            return Some(if kind == EVENT_KIND_ANCHOR_RESOLVED {
                Self::Resolved { subject, day }
            } else {
                Self::Missed { subject, day }
            });
        }
        None
    }
}

/// Encodes the `fate.anchor_due` payload.
#[must_use]
pub fn due_payload(record: &AnchorRecord) -> Vec<u8> {
    let mut payload = Vec::with_capacity(ANCHOR_DUE_LEN);
    payload.extend_from_slice(&record.subject.raw().to_le_bytes());
    payload.push(record.kind.code());
    payload.push(record.cause.code());
    payload.extend_from_slice(&record.day.to_le_bytes());
    payload.extend_from_slice(&record.due_day.to_le_bytes());
    payload.extend_from_slice(&record.grace_day.to_le_bytes());
    payload
}

/// Encodes an outcome payload (`*_resolved` / `*_missed`).
#[must_use]
pub fn outcome_payload(subject: EntityId, kind: AnchorKind, day: u32) -> Vec<u8> {
    let mut payload = Vec::with_capacity(ANCHOR_OUTCOME_LEN);
    payload.extend_from_slice(&subject.raw().to_le_bytes());
    payload.push(kind.code());
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

/// The label an anchor of `kind` carries, when the cause is not known.
#[must_use]
pub const fn anchor_label(kind: AnchorKind) -> &'static str {
    match kind {
        AnchorKind::TurningPoint => AnchorCause::Migration.label(),
        AnchorKind::Doom => AnchorCause::Disaster.label(),
        AnchorKind::Rise => AnchorCause::Turning.label(),
    }
}

/// Classifies a committed event into the anchor cause it could resolve, if any.
///
/// This is the modern form of the old `classifyFateAnchor`: it reads the kinds this kernel
/// emits rather than a `disasterType` string on a bus event.
#[must_use]
pub fn classify_anchor(kind: &str) -> Option<AnchorCause> {
    match kind {
        "nature.disaster.start" | "nature.weather.extreme" => Some(AnchorCause::Disaster),
        "nature.plague.start" => Some(AnchorCause::Plague),
        "nature.population.migration" => Some(AnchorCause::Migration),
        "military.war" | "military.battle" | "underworld.gang_hit" => Some(AnchorCause::Conflict),
        "culture.reference" => Some(AnchorCause::Turning),
        _ => None,
    }
}

/// The kind qualification for `fate.anchor_due`.
///
/// # Errors
///
/// Returns [`DomainError`] when [`EVENT_KIND_ANCHOR_DUE`] is not a valid kind literal.
pub fn due_kind() -> Result<KindId, DomainError> {
    KindId::new(EVENT_KIND_ANCHOR_DUE)
}

/// The fate-engine system: files anchors, resolves them, expires them (id 36).
pub const SYSTEM_ID: SystemId = SystemId::new(36);

/// Cadence: the old service rolled once a year, and so does this — every tick, but only acting
/// on the first tick of a world year.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// At most this many anchors are selected in one world year.
pub const MAX_ANCHORS_PER_YEAR: usize = 8;

/// What the fate engine declares it reads and writes.
///
/// It reads `Society` because an anchor is only filed for a living being, and `Physical`
/// because a being's region is where a disaster has to reach.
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

/// The fate engine.
#[derive(Debug, Default)]
pub struct FateSystem;

impl FateSystem {
    /// Creates the system.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl System for FateSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let days_per_year = crate::culture::days_per_year(cx.state);
        if days_per_year == 0 {
            return Ok(());
        }
        // A world with no region has nowhere for a fate to hang, so it is inert rather than
        // broken — the same lesson JOB-0042 §5.2 paid for with a fault-injection window. The
        // world id is not used as a fact subject: an anchor is that being's story, so every
        // fact about it hangs off the being (see step 3 for the one place that used to hang
        // them all off the world's first region).
        if crate::politics::world_subject(cx.state).is_none() {
            return Ok(());
        }
        let today = crate::culture::day_of(cx.state, now);
        let ledger = AnchorLedger::fold(cx.state, now);
        let due_kind_id = match due_kind() {
            Ok(kind) => kind,
            Err(source) => {
                return Err(SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: source.to_string(),
                });
            }
        };

        // 1. Expire: a grace that has run out is a fact, so a reader can tell "never fired"
        //    from "never offered".
        for record in ledger.lapsed_on(today) {
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(
                    match KindId::new(EVENT_KIND_ANCHOR_MISSED) {
                        Ok(kind) => kind,
                        Err(source) => {
                            return Err(SystemError::InvalidChange {
                                system: SYSTEM_ID,
                                detail: source.to_string(),
                            });
                        }
                    },
                    EventActor::System(SYSTEM_ID),
                    record.subject,
                )
                .with_payload(Payload::new(outcome_payload(
                    record.subject,
                    record.kind,
                    today,
                ))),
            });
        }

        // 2. Resolve: an open anchor whose cause arrived this tick is paid off. An anchor does
        //    not pay off before its moment: `due_day` is what makes it a turn in the story
        //    rather than a description of the present.
        for record in &ledger.records {
            if !record.fires_on(today) {
                continue;
            }
            let Some(being) = cx.state.society.beings.get(&record.subject) else {
                continue;
            };
            if !being.alive {
                // A dead being's story is settled by its death; the anchor is resolved by
                // `being.died` on the tick it lands, not here.
                continue;
            }
            let reached = cx.events.iter().any(|event| {
                classify_anchor(event.kind().as_str()) == Some(record.cause)
                    && event.subject() == record.subject
            });
            if !reached {
                continue;
            }
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(
                    match KindId::new(EVENT_KIND_ANCHOR_RESOLVED) {
                        Ok(kind) => kind,
                        Err(source) => {
                            return Err(SystemError::InvalidChange {
                                system: SYSTEM_ID,
                                detail: source.to_string(),
                            });
                        }
                    },
                    EventActor::System(SYSTEM_ID),
                    record.subject,
                )
                .with_payload(Payload::new(outcome_payload(
                    record.subject,
                    record.kind,
                    today,
                ))),
            });
        }

        // 3. Select: on the first tick of the first day of a world year, file new anchors for
        //    beings that have none open. The old service rolled a probability per anchor; here
        //    the roll is one draw per year against the same constant.
        //
        //    `day_of_year == 0` alone is true for all twenty-four ticks of the first day, and a
        //    cap of eight checked per tick would file eight more anchors on every one of those
        //    ticks: the cap has to bound the *year*, so the day boundary is the gate. A world
        //    of twenty beings filed twenty anchors before this gate existed.
        if crate::culture::day_of_year(cx.state, now) != 0
            || !crate::tick::is_first_tick_of_day(cx.state, now)
        {
            return Ok(());
        }
        let mut selected = 0_usize;
        let mut candidates: Vec<(EntityId, AnchorCause)> = Vec::new();
        for being in cx.state.society.beings.values() {
            if !being.alive {
                continue;
            }
            if ledger.open_for(being.id).is_some() {
                continue;
            }
            if ledger.filed_for(being.id, AnchorCause::Turning, today) {
                continue;
            }
            // The cause is what the world is doing to this being, not what the being wants:
            // a being in a region whose weather is extreme gets a disaster anchor, one whose
            // region is emptying gets a migration anchor, and everyone else gets a quiet turn.
            let cause = cause_for(cx.state, being.location, cx.events);
            candidates.push((being.id, cause));
        }
        // Deterministic order and a cap: the roll must not depend on map iteration order and
        // one year may not file an anchor for every being in the world.
        candidates.sort_by_key(|(id, _)| id.raw());
        for (id, cause) in candidates {
            if selected >= MAX_ANCHORS_PER_YEAR {
                break;
            }
            let mut stream = cx.rng.stream(id, world_rng::Purpose::Fate);
            let roll = stream
                .next_u32_below(u32::try_from(BP_SCALE).unwrap_or(10_000))
                .map_err(|source| SystemError::Rng {
                    system: SYSTEM_ID,
                    source,
                })?;
            if i32::try_from(roll).unwrap_or(BP_SCALE)
                >= effective_probability_bp(ANCHOR_GRACE_YEARS)
            {
                continue;
            }
            let year_days = u32::try_from(days_per_year).unwrap_or(u32::MAX);
            let record = AnchorRecord::new(id, cause, today, year_days);
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(due_kind_id.clone(), EventActor::System(SYSTEM_ID), id)
                    .with_payload(Payload::new(due_payload(&record))),
            });
            // One anchor a being, one anchor a year per cause: the fold cannot see this
            // change set yet, so the local budget is what stops a double filing.
            selected += 1;
            // The record is also written into the world's anchor map so the cognition layer
            // can act on it. This is the one write that is not a fact: `Narrative.anchors`
            // exists for exactly this (see `docs/05` §7.3).
            //
            // The tick is the *next* one, not this one. `DecideLocal` runs before
            // `ResolveDomains`, so every being has already decided by the time this system
            // writes: an anchor keyed at `now` would land in a slot no decision ever reads,
            // and would be a fact permanently invisible to its only consumer.
            out.push(Mutation::TakeAnchor {
                being: id,
                anchor: record.as_anchor(),
                tick: now.next(),
            });
        }
        Ok(())
    }
}

/// What cause a being's own region suggests, falling back to a quiet turn.
fn cause_for(
    state: &crate::state::WorldState,
    location: EntityId,
    events: &[EventEnvelope],
) -> AnchorCause {
    let region = state
        .physical
        .locations
        .get(&location)
        .map(|record| record.region);
    if let Some(region) = region
        && crate::nature::hazard::plague_active(state, region)
    {
        return AnchorCause::Plague;
    }
    for event in events {
        if let Some(cause) = classify_anchor(event.kind().as_str()) {
            return cause;
        }
    }
    AnchorCause::Turning
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::EventSequence;

    fn region() -> EntityId {
        EntityId::from_parts(world_domain::EntityKind::Region, 1).expect("region id")
    }

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(world_domain::EntityKind::Being, counter).expect("being id")
    }

    fn envelope(kind: &str, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            world_domain::EventId::new("evt_1").expect("event id"),
            world_domain::WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(1),
            KindId::new(kind).expect("kind"),
            EventActor::System(SYSTEM_ID),
            subject,
            Payload::new(payload),
            None,
        )
    }

    #[test]
    fn the_grace_is_three_years_and_the_windows_are_ordered() {
        for days_per_year in [360_u32, 365, 400] {
            let record = AnchorRecord::new(being(1), AnchorCause::Conflict, 0, days_per_year);
            assert_eq!(record.due_day, days_per_year);
            assert_eq!(record.grace_day, days_per_year * ANCHOR_GRACE_YEARS);
            assert!(record.due_day > record.day);
            assert!(record.grace_day > record.due_day);
        }
        assert_eq!(ANCHOR_GRACE_YEARS, 3, "the old number, verbatim");
    }

    #[test]
    fn a_record_does_not_fire_before_its_due_day_and_stops_at_its_grace_day() {
        let record = AnchorRecord::new(being(1), AnchorCause::Disaster, 0, 360);
        assert!(!record.fires_on(0));
        assert!(!record.fires_on(359));
        assert!(record.fires_on(360));
        assert!(record.fires_on(1079));
        assert!(!record.fires_on(1080));
        assert!(record.lapsed_on(1080));
        assert!(!record.lapsed_on(1079));
    }

    #[test]
    fn a_failed_roll_stays_alive_because_the_grace_keeps_it_rolling() {
        // The old rule is the reason `is_due` is a window and not a single day: the anchor
        // rolls again next year as long as the grace holds.
        let record = AnchorRecord::new(being(1), AnchorCause::Plague, 0, 360);
        for day in [360_u32, 720, 1_079] {
            assert!(record.fires_on(day), "a rolled-again anchor is still due");
        }
    }

    #[test]
    fn the_probability_rises_as_the_grace_runs_out_and_is_capped() {
        assert_eq!(effective_probability_bp(3), ANCHOR_PROBABILITY_BP);
        assert_eq!(
            effective_probability_bp(2),
            ANCHOR_PROBABILITY_BP + ANCHOR_PROBABILITY_BP / 3
        );
        assert_eq!(
            effective_probability_bp(1),
            ANCHOR_PROBABILITY_BP + 2 * ANCHOR_PROBABILITY_BP / 3
        );
        assert!(effective_probability_bp(0) <= BP_SCALE);
        for left in 0..=5 {
            assert!(effective_probability_bp(left) <= BP_SCALE);
        }
    }

    #[test]
    fn a_record_round_trips_through_its_payload() {
        let record = AnchorRecord::new(being(7), AnchorCause::Migration, 40, 360);
        let event = envelope(EVENT_KIND_ANCHOR_DUE, region(), due_payload(&record));
        assert_eq!(
            AnchorFact::from_event(&event),
            Some(AnchorFact::Due(record))
        );
        assert_eq!(
            due_payload(&record).len(),
            ANCHOR_DUE_LEN,
            "payload is frozen"
        );

        let resolved = envelope(
            EVENT_KIND_ANCHOR_RESOLVED,
            record.subject,
            outcome_payload(record.subject, record.kind, 500),
        );
        assert_eq!(
            AnchorFact::from_event(&resolved),
            Some(AnchorFact::Resolved {
                subject: record.subject,
                day: 500
            })
        );
        let missed = envelope(
            EVENT_KIND_ANCHOR_MISSED,
            record.subject,
            outcome_payload(record.subject, record.kind, 1_080),
        );
        assert_eq!(
            AnchorFact::from_event(&missed),
            Some(AnchorFact::Missed {
                subject: record.subject,
                day: 1_080
            })
        );
    }

    #[test]
    fn a_fact_with_an_impossible_window_is_refused() {
        let record = AnchorRecord::new(being(7), AnchorCause::Plague, 40, 360);
        let mut payload = due_payload(&record);
        // due_day <= day: not a future moment at all.
        payload[22..26].copy_from_slice(&record.day.to_le_bytes());
        let event = envelope(EVENT_KIND_ANCHOR_DUE, region(), payload);
        assert_eq!(AnchorFact::from_event(&event), None);

        // An unknown story beat is refused, so a future schema cannot be read as this one.
        let mut bytes = due_payload(&record);
        bytes[16] = 9;
        assert_eq!(
            AnchorFact::from_event(&envelope(EVENT_KIND_ANCHOR_DUE, region(), bytes)),
            None
        );
    }

    #[test]
    fn the_ledger_resolves_and_expires_without_duplicating() {
        let mut ledger = AnchorLedger::default();
        let record = AnchorRecord::new(being(1), AnchorCause::Conflict, 10, 360);
        ledger.register(record);
        ledger.register(record);
        assert_eq!(ledger.len(), 1, "the same filing is not counted twice");

        ledger.resolve(being(1));
        assert_eq!(ledger.open_for(being(1)), None);
        assert!(ledger.records()[0].resolved);
        assert!(
            !ledger.records()[0].fires_on(400),
            "a resolved anchor never fires"
        );

        let mut other = AnchorLedger::default();
        other.register(AnchorRecord::new(being(2), AnchorCause::Plague, 10, 360));
        other.miss(being(2));
        assert!(other.records()[0].missed);
        assert!(
            !other.records()[0].lapsed_on(5_000),
            "a missed anchor is already settled"
        );
    }

    #[test]
    fn the_cause_decides_the_story_beat() {
        assert_eq!(AnchorCause::Disaster.anchor_kind(), AnchorKind::Doom);
        assert_eq!(AnchorCause::Plague.anchor_kind(), AnchorKind::Doom);
        assert_eq!(
            AnchorCause::Migration.anchor_kind(),
            AnchorKind::TurningPoint
        );
        assert_eq!(
            AnchorCause::Conflict.anchor_kind(),
            AnchorKind::TurningPoint
        );
        assert_eq!(AnchorCause::Turning.anchor_kind(), AnchorKind::Rise);
        for cause in AnchorCause::ALL {
            assert_eq!(AnchorCause::from_code(cause.code()), Some(cause));
            assert!(!cause.label().is_empty());
            assert!(!cause.as_str().is_empty());
        }
        assert_eq!(AnchorCause::from_code(5), None);
    }

    #[test]
    fn the_classifier_reads_the_kinds_this_world_actually_emits() {
        assert_eq!(
            classify_anchor("nature.disaster.start"),
            Some(AnchorCause::Disaster)
        );
        assert_eq!(
            classify_anchor("nature.plague.start"),
            Some(AnchorCause::Plague)
        );
        assert_eq!(
            classify_anchor("nature.population.migration"),
            Some(AnchorCause::Migration)
        );
        assert_eq!(classify_anchor("military.war"), Some(AnchorCause::Conflict));
        assert_eq!(classify_anchor("being.born"), None);
        assert_eq!(classify_anchor("trade.clearing"), None);
    }

    #[test]
    fn the_system_declares_the_one_lens_it_writes() {
        assert_eq!(META.writes, &[StateLens::Narrative]);
        assert_eq!(META.stage, Stage::ResolveDomains);
        assert_eq!(META.id.get(), 36);
        // `parallel_safe` is a `const` field, so clippy can fold the assertion at compile time;
        // stating it in a const block keeps the declaration pinned without a runtime assert.
        const { assert!(!META.parallel_safe) };
    }
}
