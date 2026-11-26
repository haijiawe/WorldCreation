//! Coverage and gap signalling, shared by every read model.
//!
//! A folded ledger answers "what happened". It cannot answer "did you see everything?", and
//! for a read model built on a prunable log that second question is the one that matters: an
//! empty ledger is indistinguishable from an unread one unless the view says so.
//!
//! [`Coverage`] is that answer. It is computed once per view, from the same event log the
//! ledger consumes, and it separates three different reasons a layer can look empty:
//!
//! * **nothing happened** — the log holds no facts of this layer's kinds,
//! * **history was dropped** — events were committed but are no longer in the log,
//! * **facts are unreadable** — the facts are there, but their payloads do not decode.
//!
//! The third one is the interesting case for these five layers. Every crate ledger calls its
//! own `from_event` and silently drops a fact whose payload is short or malformed, so a
//! truncated payload looks exactly like an event that never happened. [`coverage_of`] runs
//! the same decoders a second time and counts the rejections, which is why a layer can now
//! report "3 facts, 2 understood" instead of pretending.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::EventEnvelope;
use world_sim::retention::{Retention, retention_of};
use world_sim::state::WorldState;

/// A decoder that answers whether one fact's payload is readable.
///
/// Every layer passes the crate's own `from_event` behind this type — the read model never
/// parses bytes itself, so a payload layout change breaks the crate and the view together
/// instead of drifting apart silently.
pub type FactDecoder = fn(&EventEnvelope) -> bool;

/// One event kind a read model folds, and how much of it survived.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct KindCoverage {
    /// The stable event kind, e.g. `industry.workshop_founded`.
    pub kind: String,
    /// The retention class the kernel assigns this kind: `durable` or `derived`.
    pub retention: String,
    /// Facts of this kind present in the log.
    pub seen: u32,
    /// Facts of this kind whose payload the crate's decoder accepted.
    pub decoded: u32,
}

impl KindCoverage {
    /// Whether some facts of this kind are in the log but did not decode.
    #[must_use]
    pub fn has_undecodable(&self) -> bool {
        self.decoded < self.seen
    }

    /// Whether the retention policy is allowed to drop this kind.
    ///
    /// Read from [`retention_of`] when the coverage is built and stored as a wire string, so
    /// this stays a comparison rather than a second call into the kernel.
    #[must_use]
    pub fn is_prunable(&self) -> bool {
        self.retention == Retention::Derived.as_str()
    }
}

/// What a read model saw of the fact log, and what it could not use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Coverage {
    /// Events in the log right now.
    pub events_in_log: u32,
    /// Events ever committed, from the narrative's next sequence number.
    pub events_committed: u32,
    /// `events_committed - events_in_log`: history the log no longer holds.
    pub pruned_events: u32,
    /// Places inside the log where the sequence numbers skip a value.
    ///
    /// Pruning removes from the front, so a skip *inside* the log means something other than
    /// retention dropped events; it is reported rather than assumed impossible.
    pub interior_gaps: u32,
    /// Lowest sequence still in the log.
    pub first_sequence: Option<u32>,
    /// Highest sequence still in the log.
    pub last_sequence: Option<u32>,
    /// Facts of this layer's kinds found in the log.
    pub facts_matched: u32,
    /// Those of them whose payload decoded.
    pub facts_decoded: u32,
    /// Those of them whose payload did not decode.
    pub undecodable_facts: u32,
    /// Per-kind detail, in the layer's own kind order.
    pub kinds: Vec<KindCoverage>,
}

impl Coverage {
    /// Whether the log holds no events at all.
    #[must_use]
    pub fn is_empty_log(&self) -> bool {
        self.events_in_log == 0
    }

    /// Whether the log is empty *even though* events were committed.
    ///
    /// This is the case a caller must not read as "nothing happened": the layer has history,
    /// the log simply no longer carries it.
    #[must_use]
    pub fn is_completely_pruned(&self) -> bool {
        self.events_in_log == 0 && self.events_committed > 0
    }

    /// Whether the log skips sequence numbers without being truncated at the front.
    #[must_use]
    pub fn has_interior_gaps(&self) -> bool {
        self.interior_gaps > 0
    }

    /// Whether this view is missing facts it should have shown.
    ///
    /// True when a payload was rejected, when a sequence number is missing from the middle of
    /// the log, or when committed events are simply not in the log any more. All three mean the
    /// same thing to a caller: the records below are not the whole story.
    ///
    /// Note that for the five layers behind these views every kind is `Durable`, so
    /// [`world_sim::retention::prune`] cannot remove their facts. A non-zero `pruned_events`
    /// here therefore means the log was rewritten outside the retention policy, which is
    /// exactly the case the view must not paper over.
    #[must_use]
    pub fn view_is_missing_facts(&self) -> bool {
        self.undecodable_facts > 0 || self.pruned_events > 0 || self.interior_gaps > 0
    }

    /// One word naming the state of this layer, for callers that would rather branch on a
    /// label than on three booleans.
    ///
    /// The order matters: unreadable payloads beat a pruned log, because a pruned log is a
    /// loss of *history* while an unreadable payload is a loss of *the fact in front of you*.
    /// `complete` is only ever returned when the records are the whole story — it is the one
    /// answer that agrees with [`Self::view_is_missing_facts`] being `false`.
    #[must_use]
    pub fn verdict(&self) -> &'static str {
        if self.undecodable_facts > 0 {
            "payloads_unreadable"
        } else if self.pruned_events > 0 {
            "log_pruned"
        } else if self.interior_gaps > 0 {
            "log_gapped"
        } else if self.facts_matched == 0 {
            "no_facts_written"
        } else {
            "complete"
        }
    }
}

/// Measures what `table` — the layer's kind-to-decoder map — found in `state`'s log.
///
/// The table doubles as the kind list, so a layer that gains a fact type only edits one slice
/// and the coverage follows.
#[must_use]
pub fn coverage_of(state: &WorldState, table: &[(&'static str, FactDecoder)]) -> Coverage {
    let events = &state.narrative.events;
    let committed = state.narrative.next_sequence.get();

    let mut kinds: Vec<KindCoverage> = table
        .iter()
        .map(|(kind, _)| KindCoverage {
            kind: (*kind).to_owned(),
            retention: retention_of(kind).as_str().to_owned(),
            seen: 0,
            decoded: 0,
        })
        .collect();

    let mut interior_gaps: u32 = 0;
    let mut previous: Option<u32> = None;
    for event in events {
        let sequence = event.sequence().get();
        if previous.is_some_and(|prior| sequence != prior.saturating_add(1)) {
            interior_gaps = interior_gaps.saturating_add(1);
        }
        previous = Some(sequence);

        let Some(index) = table
            .iter()
            .position(|(kind, _)| *kind == event.kind().as_str())
        else {
            continue;
        };
        kinds[index].seen = kinds[index].seen.saturating_add(1);
        if (table[index].1)(event) {
            kinds[index].decoded = kinds[index].decoded.saturating_add(1);
        }
    }

    let events_in_log = u32::try_from(events.len()).unwrap_or(u32::MAX);
    let facts_matched: u32 = kinds.iter().map(|kind| kind.seen).sum();
    let facts_decoded: u32 = kinds.iter().map(|kind| kind.decoded).sum();

    Coverage {
        events_in_log,
        events_committed: committed,
        pruned_events: committed.saturating_sub(events_in_log),
        interior_gaps,
        first_sequence: events.first().map(|event| event.sequence().get()),
        last_sequence: events.last().map(|event| event.sequence().get()),
        facts_matched,
        facts_decoded,
        undecodable_facts: facts_matched.saturating_sub(facts_decoded),
        kinds,
    }
}
