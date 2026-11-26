//! Read models for the simulation layers that only write facts.
//!
//! Six layers of the simulation never write derived state: `politics` (systems 28/29/30),
//! `military` (31/32), `exploration` (33/34), `stage` (35/36), `industry` (37) and `culture`
//! (24). Each of them appends [`world_domain::EventEnvelope`] facts to the log and nothing else, so
//! everything a caller can see about them is a *fold of the fact log*.
//!
//! That fold already exists inside `world-sim`: every layer owns a ledger with a
//! `from_events` or `fold` entry point that turns facts into records. These views are a thin
//! read-model layer on top of those ledgers — they never re-decode a payload by hand, and
//! they never invent a record the crate cannot produce. What they add is:
//!
//! * **Wire shapes.** Base32 [`EntityId`]s and decimal `u64` ids become `String`, every enum
//!   becomes its stable wire name, and basis points stay `i32`/`i16` numbers. This follows
//!   the same rules the projection DTOs already use, so one JSON dialect covers the app.
//! * **Names.** Callers get the being, faction, location and region names beside the ids.
//! * **A coverage signal.** [`coverage::Coverage`] says how many facts of each kind the log
//!   held, how many the crate's own decoder could read, and how many were pruned. A read
//!   model that silently returns an empty ledger is a lie; this one can be asked.
//!
//! # Reading the coverage signal
//!
//! [`coverage::Coverage::verdict`] names the four possible states of a layer:
//!
//! | verdict | meaning |
//! | --- | --- |
//! | `no_facts_written` | the log is empty because nothing happened yet |
//! | `log_pruned` | the log is empty even though events were committed: history was dropped |
//! | `payloads_unreadable` | facts are present but the crate's decoder rejected their payloads |
//! | `complete` | every fact of every kind folded cleanly |
//!
//! # Why "pruned" cannot hide these six layers
//!
//! [`world_sim::retention`] classifies each kind as `Durable` or `Derived`; only the `Derived`
//! ones are pruned, and the brief's five layers write `Durable` kinds only — culture's kinds
//! are not on the `Derived` list either, so it holds for all six. So for these six views a
//! pruned log is impossible *by protocol* — but [`coverage::Coverage`] still
//! reports it as data rather than asserting it, because the day a layer's kind is
//! reclassified is the day a silent empty view would become a lie.

use world_domain::EntityId;
use world_sim::state::WorldState;

pub mod coverage;
pub mod culture;
pub mod exploration;
pub mod industry;
pub mod military;
pub mod politics;
pub mod stage;

/// The human-readable name of whatever entity `id` names, if the world knows it.
///
/// Reads the state's own maps, so an id that was never materialised — a synthetic test id, a
/// region that no longer exists — simply has no name rather than a made-up one.
///
/// `pub(crate)` 是因为 [`crate::state_view`] 那一族也要在同一批状态 map 里查名字：名字只有
/// 一套查法，两个族各写一份就会在下一次加实体种类时分叉。
pub(crate) fn display_name(state: &WorldState, id: EntityId) -> Option<String> {
    state
        .physical
        .locations
        .get(&id)
        .map(|location| location.name.clone())
        .or_else(|| {
            state
                .society
                .beings
                .get(&id)
                .map(|being| being.name.clone())
        })
        .or_else(|| {
            state
                .society
                .factions
                .get(&id)
                .map(|faction| faction.name.clone())
        })
        .or_else(|| {
            state
                .physical
                .regions
                .get(&id)
                .map(|region| region.name.clone())
        })
}
