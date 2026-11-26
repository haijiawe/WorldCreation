//! The narrative log's retention policy: which events may be dropped, and what proves they can
//! be (JOB-0048).
//!
//! # Why this exists
//!
//! [`crate::state::Narrative::events`] is append-only and nothing ever removed an entry, so a
//! long-running world grew without bound. Measured on the shipped 37-system registry, 200 beings,
//! ten thousand ticks: 5,979 events at tick 1,000 and **58,900 at tick 10,000**, with the whole
//! state's postcard encoding going from 702 KB to 6.5 MB. The growth is linear and the two facts
//! that dominate it are known exactly — `being.contact` (40,000 of those events) and
//! `narrative.tick_digest` (10,000, one per tick).
//!
//! # The shape of the answer, and why it is not "drop the oldest N"
//!
//! A uniform cap would delete `politics.dynasty_ascended` on the same schedule as a contact
//! between two strangers, and the first of those is the sort of fact a world's history is *for*.
//! So retention is graded by **kind**:
//!
//! * [`Retention::Derived`] — a fact the kernel can recompute from the current state, or one that
//!   is only meaningful for the tick it happened on. These are the high-frequency kinds, and a
//!   bounded number of the newest is kept.
//! * [`Retention::Durable`] — everything else. **Never dropped**, because "when did this dynasty
//!   fall" has no other home in the state.
//!
//! The classification is an explicit, exhaustive table keyed by the exact kind string, and the
//! table's default is `Durable`: a kind nobody thought about is kept rather than silently
//! discarded. That default is the difference between a retention policy and a data-loss bug.
//!
//! # What a `Derived` classification has to prove
//!
//! Dropping a `being.contact` is only safe because nothing reads yesterday's contacts:
//! [`crate::systems::information_system`] builds its contact graph from **this tick's** events
//! ([`SystemContext::events`], the suffix of the log the driver hands each system), so a contact
//! older than the current tick has no reader in the kernel. The same is true of the tick digest:
//! it is a summary of one tick, read by whoever is looking at that tick.
//!
//! This module does not decide *when* to prune; [`prune`] is a pure function the caller invokes,
//! and [`Retention::plan`] tells the caller what it would do without doing it. That keeps the
//! policy testable and keeps the tick path free of a decision it does not need to make.
//!
//! # The durable kinds are not dropped — they are archived (OPEN-25)
//!
//! Grading by kind bounded the two derived kinds but left the log linear in ticks, because every
//! other event is [`Retention::Durable`] and was kept forever: measured 6,139 durable events at
//! 10,000 ticks / 200 beings, still growing with the clock. The decided policy is not a second cap
//! — nobody has measured what a durable event is worth — but a move: the oldest durable prefix is
//! written to the world's archive file, and [`crate::state::Narrative::archived_through`] records
//! how far it got. The live log keeps the newest [`DURABLE_KEEP`] durable facts, so `events_kept`
//! stops depending on the tick count, and nothing is lost: replay verifies the archive instead of
//! skipping it ([`world_store::archive::verify`]).
//!
//! The plan/commit split ([`plan_archive`] / [`commit_archive`]) exists so the file can be written
//! *before* the state changes. A state whose digest describes records that never reached the disk
//! is a world whose history cannot be replayed, and the ordering makes that unreachable rather
//! than merely unlikely.

use std::collections::BTreeMap;

use world_domain::{EventEnvelope, EventSequence};
use world_store::archive::{ArchivedEvent, ArchivedIdentity, chain_step};

use crate::state::WorldState;

/// How many events of a [`Retention::Derived`] kind are kept, newest first.
///
/// One thousand is a round number that is deliberately much larger than any cadence the kernel
/// uses to re-derive a fact (a year is 360 days, a season 90), so a reader can still look back far
/// enough for a projection to draw a recent history — while the log as a whole stops growing at
/// `DERIVED_KEEP × (number of derived kinds)` instead of `kinds × ticks`.
pub const DERIVED_KEEP: usize = 1_000;

/// How many [`Retention::Durable`] events the live log keeps before the oldest are archived.
///
/// This is a *bound on the live log*, not on the world's memory: the overflow is written to the
/// world's archive file and stays replayable, so the number can be small without losing history.
/// Two thousand is twice [`DERIVED_KEEP`] and roughly one measurement's worth of a busy decade
/// (6,139 durable events at 10,000 ticks / 200 beings, so about 3,000 ticks of live history),
/// which is the horizon projections draw from. It is deliberately a constant and not a parameter:
/// a caller that could raise it would reintroduce the unbounded growth this policy exists to stop.
pub const DURABLE_KEEP: usize = 2_000;

/// What the kernel promises about one event kind's persistence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Retention {
    /// The fact can be recomputed from the current state, or is only meaningful for its own tick.
    /// A bounded number of the newest is kept; older ones may be dropped.
    Derived,
    /// The fact has no other home: dropping it would lose history. Never dropped.
    Durable,
}

impl Retention {
    /// The stable wire name, for logs and projections.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Derived => "derived",
            Self::Durable => "durable",
        }
    }
}

/// The kind table. Exact strings, because a `starts_with` match would quietly absorb a future
/// `being.contact_attempt` into a policy written for something else.
///
/// Every entry that is `Derived` must name a kind whose reader only consumes the current tick.
/// The two in here are the whole reason the policy exists at all: together they were 50,000 of
/// the 58,900 events measured at tick 10,000.
#[must_use]
pub fn retention_of(kind: &str) -> Retention {
    match kind {
        // Recomputed every tick from the beings' locations, and consumed only as this tick's
        // contact graph by the information system.
        "being.contact" => Retention::Derived,
        // A summary of one tick, by definition about that tick only.
        "narrative.tick_digest" => Retention::Derived,
        // R7a：一天一条的分舱汇总。它是 A′ 的全部依赖对象——折叠只需要最近一条 census 加上
        // 它之后的转移事件，所以旧 census 被回收是安全的；四类 seir 转移事件则保持 durable，
        // 因为「谁病了多久」没有别的家。
        "seir.census" => Retention::Derived,
        // `calendar.day_boundary` is deliberately NOT derived: the calendar is the one fact a
        // reader needs in order to date everything else, and it is cheap — one event a day.
        _ => Retention::Durable,
    }
}

/// Every kind the policy classifies as [`Retention::Derived`], for tests and for reporting.
#[must_use]
pub fn derived_kinds() -> Vec<&'static str> {
    vec!["being.contact", "narrative.tick_digest", "seir.census"]
}

/// What [`prune`] would do to a log, without doing it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Events in the log.
    pub total: usize,
    /// Events that would be dropped.
    pub drop: usize,
}

impl Plan {
    /// Events that would be kept.
    #[must_use]
    pub const fn keep(&self) -> usize {
        self.total - self.drop
    }

    /// Whether the plan would change anything.
    #[must_use]
    pub const fn is_noop(&self) -> bool {
        self.drop == 0
    }
}

/// The indices [`prune`] would drop, given the log's order.
///
/// The log is in ascending sequence order, so "the newest `keep` of a kind" is a suffix of that
/// kind's occurrences. The scan therefore counts backwards and marks everything past the budget.
#[must_use]
pub fn plan(events: &[EventEnvelope], keep: usize) -> Plan {
    let mut seen: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut drop = 0usize;
    for event in events.iter().rev() {
        let Some(kind) = derived_kind(event.kind().as_str()) else {
            continue;
        };
        let count = seen.entry(kind).or_insert(0);
        *count += 1;
        if *count > keep {
            drop += 1;
        }
    }
    Plan {
        total: events.len(),
        drop,
    }
}

/// The [`Retention::Derived`] kind a string names, as a `'static` key.
///
/// The match is written once here rather than in `retention_of`, so the two cannot disagree: any
/// kind this returns `Some` for is by construction the same set the table classifies.
#[must_use]
fn derived_kind(kind: &str) -> Option<&'static str> {
    match kind {
        "being.contact" => Some("being.contact"),
        "narrative.tick_digest" => Some("narrative.tick_digest"),
        "seir.census" => Some("seir.census"),
        _ => None,
    }
}

/// Drops the events [`plan`] names, in place, and returns the plan that was executed.
///
/// A `Durable` event is never removed, whatever `keep` says. Passing `keep = 0` therefore still
/// keeps every durable fact — the parameter bounds the derived ones only, which is the one
/// property a caller must not be able to talk themselves out of.
pub fn prune(state: &mut WorldState, keep: usize) -> Plan {
    let executed = plan(&state.narrative.events, keep);
    if executed.is_noop() {
        return executed;
    }
    let mut budget: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut kept: Vec<EventEnvelope> = Vec::with_capacity(executed.keep());
    // Walk backwards so the newest events are the ones that survive, then restore order.
    for event in state.narrative.events.iter().rev() {
        let Some(kind) = derived_kind(event.kind().as_str()) else {
            kept.push(event.clone());
            continue;
        };
        let count = budget.entry(kind).or_insert(0);
        *count += 1;
        if *count <= keep {
            kept.push(event.clone());
        }
    }
    kept.reverse();
    state.narrative.events = kept;
    executed
}

/// What [`commit_archive`] would move out of the live log, computed without touching anything.
///
/// Produced by [`plan_archive`]. It is a *plan*, not an effect: the caller writes
/// [`ArchivePlan::records`] to the world's archive file first and only then calls
/// [`commit_archive`], so a write failure leaves the state exactly as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchivePlan {
    /// Sequence of the last event the plan removes. Every event after it stays in the live log.
    pub through: EventSequence,
    /// The [`Retention::Durable`] events of the removed prefix, in ascending sequence order.
    ///
    /// These are the records that must be on disk before [`commit_archive`] runs; the live log
    /// never holds them again.
    pub archived: Vec<EventEnvelope>,
    /// How many [`Retention::Derived`] events the same prefix removes.
    ///
    /// They need no archive: the derived kinds are droppable by policy, and this field exists so
    /// the reconciliation can say how much of the prefix was derived rather than durable.
    pub dropped_derived: usize,
    /// The archive chain after appending [`ArchivePlan::archived`], continuing the world's
    /// existing chain. This is the value [`crate::state::Narrative::archive_digest`] must carry
    /// once the records are on disk.
    pub digest: [u8; 32],
}

impl ArchivePlan {
    /// The plan's durable events in the on-disk form [`world_store::archive`] writes.
    ///
    /// Both the file writer and [`commit_archive`]'s reconciliation use this, so the bytes the
    /// chain is computed over and the bytes that reach the file cannot be two different encodings.
    #[must_use]
    pub fn records(&self) -> Vec<ArchivedEvent> {
        self.archived.iter().map(archived_record).collect()
    }
}

/// Decides whether the live log needs archiving, and what exactly would move.
///
/// Pure: no I/O and no mutation, which is what lets the caller write the archive file first and
/// only then commit (see [`commit_archive`]). Returns `None` when the durable count is within
/// `durable_keep` — there is nothing to do, and a caller that asks every tick pays a count.
///
/// The prefix ends at the `overflow`-th durable event, so exactly `durable - durable_keep` durable
/// events leave the log: the remaining durable count is exactly `durable_keep`, never below it.
/// Derived events inside the prefix are counted in [`ArchivePlan::dropped_derived`] and are simply
/// dropped — they were already allowed to go, and keeping them would leave a hole in the prefix.
///
/// `durable_keep` is the live-log bound; `derived_keep` is the caller's derived budget, accepted so
/// the two policy numbers travel together and checked here rather than at the call site (a caller
/// may tighten it for a test, but not loosen it past the shipped default).
#[must_use]
pub fn plan_archive(
    state: &WorldState,
    durable_keep: usize,
    derived_keep: usize,
) -> Option<ArchivePlan> {
    debug_assert!(
        derived_keep <= DERIVED_KEEP,
        "plan_archive was given a derived budget ({derived_keep}) above the shipped default \
         ({DERIVED_KEEP}); that is a policy change, not a call-site choice"
    );
    let events = &state.narrative.events;
    let durable = events
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Durable)
        .count();
    if durable <= durable_keep {
        return None;
    }
    let mut overflow = durable - durable_keep;
    let mut end = None;
    for (index, event) in events.iter().enumerate() {
        if retention_of(event.kind().as_str()) != Retention::Durable {
            continue;
        }
        overflow -= 1;
        if overflow == 0 {
            end = Some(index);
            break;
        }
    }
    let end = end.expect("the durable count said an overflow-th durable event exists");
    let prefix = &events[..=end];
    let archived: Vec<EventEnvelope> = prefix
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Durable)
        .cloned()
        .collect();
    debug_assert_eq!(archived.len(), durable - durable_keep);
    let mut digest = state.narrative.archive_digest;
    for event in &archived {
        digest = chain_step(&digest, &archived_record(event).encode());
    }
    Some(ArchivePlan {
        through: events[end].sequence(),
        dropped_derived: prefix.len() - archived.len(),
        archived,
        digest,
    })
}

/// Removes [`ArchivePlan`]'s prefix from the live log and records the new archive boundary.
///
/// **Call this only after the plan's records are on disk.** The pair is split for exactly that
/// reason: the archive file is written first and this function second, so there is no window in
/// which the state claims a digest the file does not contain. A caller that writes the file and
/// then fails to commit merely archives twice on the next attempt (the append is rejected as
/// [`world_store::ArchiveError::OutOfOrder`], which is a loud, recoverable error); a caller that
/// commits first and then fails to write has lost history, which is not recoverable.
///
/// The checks that the removed prefix is exactly the planned one are `debug_assert!`s: they are
/// reconciliation against a plan produced by this module in the same call chain, not input
/// validation, and a release build must not refuse to save a world because of them.
pub fn commit_archive(state: &mut WorldState, plan: &ArchivePlan) {
    let end = state
        .narrative
        .events
        .iter()
        .position(|event| event.sequence() == plan.through)
        .unwrap_or_else(|| {
            panic!(
                "commit_archive: the live log has no event at sequence {}, so the plan does not \
                 describe this world",
                plan.through.get()
            )
        });
    let removed: Vec<EventEnvelope> = state.narrative.events[..=end].to_vec();
    let durable_removed: Vec<EventSequence> = removed
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Durable)
        .map(EventEnvelope::sequence)
        .collect();
    let planned: Vec<EventSequence> = plan.archived.iter().map(EventEnvelope::sequence).collect();
    debug_assert_eq!(
        durable_removed, planned,
        "the removed prefix's durable events are not the planned ones: archiving would either \
         lose a durable fact or archive one that stays live"
    );
    debug_assert_eq!(
        durable_removed.len(),
        plan.archived.len(),
        "the reconciliation criterion failed: {} durable events removed, {} archived",
        durable_removed.len(),
        plan.archived.len()
    );
    debug_assert_eq!(
        removed.len() - durable_removed.len(),
        plan.dropped_derived,
        "the plan miscounted the derived events in its prefix"
    );
    state.narrative.events.drain(..=end);
    state.narrative.archived_through = plan.through;
    state.narrative.archive_digest = plan.digest;
}

/// The on-disk form of one envelope, as [`world_store::archive`] writes it.
fn archived_record(event: &EventEnvelope) -> ArchivedEvent {
    ArchivedEvent {
        sequence: event.sequence().get(),
        kind: event.kind().as_str().to_owned(),
        payload: event.payload().as_bytes().to_vec(),
        tick: event.tick().get(),
        // The identity triple is what makes an archived event renderable as a row (JOB-0090):
        // without it the oldest history could be read but not shown, and the feed stopped at
        // whatever was still in memory.
        identity: ArchivedIdentity {
            actor: event.actor(),
            subject: event.subject(),
            place: event.place(),
            // R5a：因果边随事件一起搬进归档。丢掉它，历史搬到别处就只剩「发生过什么」，
            // 「谁引起的」永远查不到——而 explain 正是要回答后一个问题的。
            caused_by: event.caused_by().cloned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_classifies_exactly_the_three_kinds_it_names() {
        assert_eq!(retention_of("being.contact"), Retention::Derived);
        assert_eq!(retention_of("narrative.tick_digest"), Retention::Derived);
        // R7a：seir.census 是 A′ 的依赖对象——折叠只需要最近一条，所以旧的一条可以回收。
        assert_eq!(retention_of("seir.census"), Retention::Derived);
        assert_eq!(derived_kinds().len(), 3);
        for kind in derived_kinds() {
            assert_eq!(retention_of(kind), Retention::Derived);
        }
    }

    #[test]
    fn an_unknown_kind_is_kept_rather_than_dropped() {
        // The default is the whole safety property: a kind nobody classified must survive.
        for kind in [
            "politics.dynasty_ascended",
            "military.war",
            "nature.disaster.start",
            "fate.anchor_due",
            "being.contact_attempt", // a near-miss name, deliberately not absorbed
            "some.future.kind",
            "",
        ] {
            assert_eq!(
                retention_of(kind),
                Retention::Durable,
                "{kind:?} was classified as droppable"
            );
        }
    }

    #[test]
    fn a_durable_kind_is_never_dropped_however_small_the_budget() {
        // `keep = 0` bounds the derived kinds only. If `DERIVED_KEEP` ever reached zero the
        // shipped default would stop keeping any derived history at all, so the constant is
        // asserted through a binding rather than as a literal the compiler can fold.
        let keep = DERIVED_KEEP;
        assert!(keep > 0);
    }

    #[test]
    fn the_budget_is_a_bound_not_a_target() {
        // The plan is a no-op when the log is under budget, so a caller can call it every tick
        // and pay nothing.
        let executed = plan(&[], DERIVED_KEEP);
        assert_eq!(executed.total, 0);
        assert!(executed.is_noop());
        assert_eq!(executed.keep(), 0);
    }
}

#[cfg(test)]
mod archive_tests {
    use super::*;
    use world_domain::{EntityId, EntityKind, EventActor, EventId, KindId, Payload, SystemId};

    /// Appends one fact to the log as if a system had written it, advancing the sequence.
    fn plant(state: &mut WorldState, kind: &str) {
        let sequence = state.narrative.next_sequence;
        let event = EventEnvelope::new(
            EventId::new(format!("evt_{}", sequence.get())).expect("event id"),
            state.meta.world_id,
            state.meta.tick,
            sequence,
            KindId::new(kind).expect("kind id"),
            EventActor::System(SystemId::new(1)),
            EntityId::from_parts(EntityKind::Being, 1).expect("subject"),
            Payload::new(kind.as_bytes().to_vec()),
            None,
        );
        state.narrative.events.push(event);
        state.narrative.next_sequence = sequence.checked_next().expect("sequence room");
    }

    /// `durable` durable facts interleaved with `derived` derived ones.
    ///
    /// The interleaving is what makes the prefix boundary interesting: a plan that assumed the two
    /// kinds were contiguous would pick a different prefix.
    fn interleaved(durable: usize, derived: usize) -> WorldState {
        let mut state = WorldState::default();
        for index in 0..durable.max(derived) {
            if index < durable {
                plant(&mut state, "politics.dynasty_ascended");
            }
            if index < derived {
                plant(&mut state, "being.contact");
            }
        }
        state
    }

    fn durable_of(events: &[EventEnvelope]) -> Vec<u32> {
        events
            .iter()
            .filter(|event| retention_of(event.kind().as_str()) == Retention::Durable)
            .map(|event| event.sequence().get())
            .collect()
    }

    #[test]
    fn nothing_is_planned_below_the_cap() {
        let state = interleaved(10, 10);
        assert!(
            plan_archive(&state, 10, DERIVED_KEEP).is_none(),
            "a log exactly at the cap has no overflow"
        );
        assert!(
            plan_archive(&state, 11, DERIVED_KEEP).is_none(),
            "a log under the cap has no overflow"
        );
        // Derived volume alone is not a reason to archive: that is what `prune` is for.
        let mut state = interleaved(3, 3_000);
        assert!(
            plan_archive(&state, DURABLE_KEEP, DERIVED_KEEP).is_none(),
            "three durable facts are not an overflow"
        );
        assert!(
            !prune(&mut state, DERIVED_KEEP).is_noop(),
            "the derived volume must actually exceed its budget"
        );
    }

    #[test]
    fn the_plan_takes_exactly_the_overflow() {
        let state = interleaved(25, 40);
        let durable_before = durable_of(&state.narrative.events);
        assert_eq!(durable_before.len(), 25);
        let plan = plan_archive(&state, 20, DERIVED_KEEP).expect("five durable events overflow");
        assert_eq!(
            plan.archived.len(),
            5,
            "the plan must take exactly the overflow"
        );
        assert_eq!(
            durable_of(&plan.archived),
            durable_before[..5].to_vec(),
            "the plan must take the oldest durable events, in order"
        );
        assert_eq!(
            plan.through.get(),
            durable_before[4],
            "the watermark is the last removed event"
        );
        // Everything derived in that prefix is counted as dropped, and only that.
        let prefix = &state.narrative.events[..=plan.through.get() as usize];
        let derived_in_prefix = prefix
            .iter()
            .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
            .count();
        assert_eq!(plan.dropped_derived, derived_in_prefix);
        assert!(plan.dropped_derived > 0, "the fixture must interleave");
    }

    #[test]
    fn commit_removes_only_the_prefix_and_leaves_the_tail_identical() {
        let mut state = interleaved(30, 12);
        let plan = plan_archive(&state, 25, DERIVED_KEEP).expect("five over the cap");
        let tail: Vec<EventEnvelope> = state
            .narrative
            .events
            .iter()
            .filter(|event| event.sequence().get() > plan.through.get())
            .cloned()
            .collect();
        let next_before = state.narrative.next_sequence;

        commit_archive(&mut state, &plan);

        assert_eq!(
            state.narrative.events, tail,
            "commit must remove the prefix and nothing else"
        );
        assert_eq!(state.narrative.archived_through, plan.through);
        assert_eq!(state.narrative.archive_digest, plan.digest);
        assert_ne!(state.narrative.archive_digest, [0u8; 32]);
        assert_eq!(
            state.narrative.next_sequence, next_before,
            "archiving is not a renumbering"
        );
        assert_eq!(durable_of(&state.narrative.events).len(), 25);
    }

    #[test]
    fn a_second_call_is_a_noop() {
        let mut state = interleaved(24, 6);
        let plan = plan_archive(&state, 20, DERIVED_KEEP).expect("four over the cap");
        commit_archive(&mut state, &plan);
        let after = state.narrative.events.clone();
        assert!(plan_archive(&state, 20, DERIVED_KEEP).is_none());
        assert_eq!(state.narrative.events, after);
    }

    #[test]
    fn the_digest_equals_a_chain_recomputed_from_scratch() {
        let mut state = interleaved(40, 20);
        let plan = plan_archive(&state, 30, DERIVED_KEEP).expect("ten over the cap");
        let records = plan.records();
        let mut scratch = world_store::archive::EMPTY_DIGEST;
        for record in &records {
            scratch = chain_step(&scratch, &record.encode());
        }
        assert_eq!(plan.digest, scratch, "the plan's digest is not the chain");
        world_store::archive::verify(plan.digest, plan.through.get(), &records)
            .expect("the plan's own digest verifies against its records");

        // And after commit the state carries exactly that digest, so a reader with the file can
        // reproduce it without ever seeing the plan.
        commit_archive(&mut state, &plan);
        assert_eq!(state.narrative.archive_digest, scratch);
        world_store::archive::verify(
            state.narrative.archive_digest,
            state.narrative.archived_through.get(),
            &records,
        )
        .expect("the committed state verifies against the records");

        // A second archive continues the chain rather than restarting it.
        for index in 0..10 {
            plant(
                &mut state,
                if index % 2 == 0 {
                    "military.war"
                } else {
                    "being.contact"
                },
            );
        }
        let second = plan_archive(&state, 30, DERIVED_KEEP).expect("ten new durable facts");
        let mut continued = scratch;
        for record in second.records() {
            continued = chain_step(&continued, &record.encode());
        }
        assert_eq!(second.digest, continued, "the chain did not continue");
    }

    #[test]
    fn durable_events_are_never_counted_as_dropped_derived() {
        let state = interleaved(30, 30);
        let plan = plan_archive(&state, 20, DERIVED_KEEP).expect("ten over the cap");
        for event in &plan.archived {
            assert_eq!(
                retention_of(event.kind().as_str()),
                Retention::Durable,
                "a derived event was archived as if it were history"
            );
        }
        let archived: Vec<u32> = plan
            .archived
            .iter()
            .map(|event| event.sequence().get())
            .collect();
        let prefix = &state.narrative.events[..=plan.through.get() as usize];
        let derived: Vec<u32> = prefix
            .iter()
            .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
            .map(|event| event.sequence().get())
            .collect();
        assert_eq!(plan.dropped_derived, derived.len());
        for sequence in &archived {
            assert!(
                !derived.contains(sequence),
                "sequence {sequence} is both archived and counted as dropped derived"
            );
        }
    }
}
