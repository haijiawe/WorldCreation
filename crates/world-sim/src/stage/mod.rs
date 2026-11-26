//! The stage layer: world mood, the dilemma grammar and the fate-anchor schedule (CAP-024).
//!
//! Three things live here, and all three are *derived* rather than stored as new fields:
//!
//! * [`ambiance`] turns committed facts (a war, a disaster, a festival) into a short-lived
//!   **stage mood** that expires on its own. This is the old `StageDirectorEngine`'s job
//!   (war 6 days / disaster 5 / festival 3, intensity scaled from magnitude) rebuilt so the
//!   mood is a **fact in the log**, not a mutable field on the state;
//! * [`dilemma`] is the choice grammar: a closed set of ten actions and three risk tiers, the
//!   sane bounds on an option, and the arithmetic that turns "what it is" into "how far it
//!   goes". Content (the words a model prints) is not this layer's business, and numbers a
//!   model prints are never believed;
//! * [`anchor`] is the fate-anchor schedule: which beings get a story-level anchor, when one
//!   is due, when the grace runs out. The [old service][`old`] rolled a dice per world year;
//!   the reason it was a service rather than an engine is the same reason it is a system here:
//!   it happens once a year, not once a tick.
//!
//! # Why the mood is a fact
//!
//! The old engine kept `ambianceOverride` on a store and pushed it into rendering. That made
//! the mood invisible to the simulation and impossible to replay. Here the mood is an
//! [`crate::stage::ambiance::AmbianceFact`] in
//! [`crate::state::Narrative::events`], so a snapshot replays it, a projection renders it,
//! and the fold that decides "which mood is showing" is a pure function of the log.
//!
//! The one thing that stays out of the state is the *lighting colour* and the prose: the
//! profile carries a stable ASCII-ish label for the archive view, and nothing generated per
//! run goes into a fact. See `docs/05` §9.6 (D-NARR-1).
//!
//! # What this layer does not do
//!
//! * It does not call a model. The dilemma layer adjudicates options a model may propose, and
//!   the proposal intake owns that round trip; here there is no IO (this crate is `io_free`).
//! * It does not write being fields. Ambiance, dilemmas and anchors are all facts about the
//!   world or about a being's *story*, never `hunger`/`energy`/`alive`.
//!
//! [`old`]: crate::stage

use world_domain::{DomainError, EntityId, EventEnvelope, KindId};

pub mod ambiance;
pub mod anchor;
pub mod dilemma;

pub use ambiance::{
    AMBIANCE_MIN_SCALE_BP, AmbianceFact, AmbianceKind, AmbianceLedger, ambiance_kind_for_event,
    intensity_bp_for, scale_bp_for, ttl_days_for,
};
pub use anchor::{
    ANCHOR_GRACE_YEARS, AnchorLedger, AnchorRecord, anchor_label, classify_anchor,
    effective_probability_bp, is_due, is_expired,
};
pub use dilemma::{
    AdjudicatedOption, DILEMMA_LABEL_MAX_CHARS, DILEMMA_MAX_OPTIONS, DILEMMA_MIN_OPTIONS,
    DILEMMA_TTL_DAYS, DilemmaAction, DilemmaOption, DilemmaProblem, DilemmaRisk, DilemmaSet,
    OptionEffect, RiskProfile, adjudicate, resolve_effect, risk_profile,
};

/// Basis-point scale for every ratio this module stores.
pub const BP_SCALE: i32 = 10_000;

/// One world day, in world ticks, as the stage layer assumes it.
///
/// This is deliberately a *fallback*: the calendar owns the real day length and
/// [`crate::culture::ticks_per_day`] answers from it. The constant exists for the pure
/// functions, which must stay callable without a [`crate::state::WorldState`].
pub const DEFAULT_TICKS_PER_DAY: u64 = 24;

/// The trailing window an ambiance fold reads, in world days.
///
/// Bigger than the longest profile TTL ([`AmbianceKind::base_ttl_days`] of 6) with room to
/// spare, so a fold never misses the fact that is keeping a mood alive.
pub const AMBIANCE_WINDOW_DAYS: u32 = 24;

/// How many days of facts an anchor fold remembers. Three grace years of 360 days, plus slack.
pub const ANCHOR_WINDOW_DAYS: u32 = 1_200;

/// Reads a 16-byte block out of a payload as an [`EntityId`], if the bytes decode.
///
/// # Errors
///
/// Returns `None` when the slice is short or the raw value is not a valid identifier; callers
/// treat that as "this fact does not decode" rather than an error to propagate.
#[must_use]
pub fn id_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    // Bounds-checked before delegating: the politics helper indexes the slice directly, so a
    // fact from another schema would abort the tick instead of merely failing to decode.
    if payload.len() < offset.saturating_add(16) {
        return None;
    }
    crate::politics::id_at(payload, offset)
}

/// Reads a 4-byte little-endian word out of a payload.
///
/// # Panics
///
/// Panics when `payload` is shorter than `offset + 4`; callers always check the payload
/// length against the fact's frozen `*_LEN` first.
#[must_use]
pub fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    crate::politics::word4(payload, offset)
}

/// Reads a 2-byte little-endian word out of a payload.
///
/// # Panics
///
/// Panics when `payload` is shorter than `offset + 2`; callers always check the payload
/// length against the fact's frozen `*_LEN` first.
#[must_use]
pub fn half(payload: &[u8], offset: usize) -> [u8; 2] {
    crate::politics::half(payload, offset)
}

/// Whether `event` carries `kind` with exactly `len` payload bytes.
#[must_use]
pub fn event_matches(event: &EventEnvelope, kind: &str, len: usize) -> bool {
    crate::politics::event_matches(event, kind, len)
}

/// The kind helper every fact module in the kernel exposes.
///
/// # Errors
///
/// Returns [`DomainError`] when `name` is not a valid kind literal.
pub fn kind_of(name: &str) -> Result<KindId, DomainError> {
    KindId::new(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_byte_helpers_agree_with_the_politics_ones() {
        let mut payload: Vec<u8> = vec![1, 2, 3, 4, 5, 6, 0, 0];
        let region = EntityId::from_parts(world_domain::EntityKind::Region, 7).expect("region id");
        payload.extend_from_slice(&region.raw().to_le_bytes());
        assert_eq!(payload.len(), 24);
        assert_eq!(word4(&payload, 0), [1, 2, 3, 4]);
        assert_eq!(half(&payload, 4), [5, 6]);
        assert_eq!(
            id_at(&payload, 8),
            Some(region),
            "a 16-byte block decodes whole"
        );
        // A read that would run off the end is refused rather than panicking: a truncated
        // payload is a fact from another schema, not a reason to abort a tick.
        assert_eq!(id_at(&payload, 9), None);
        assert_eq!(id_at(&payload, payload.len()), None);
    }

    #[test]
    fn the_windows_cover_the_longest_ttl_and_the_grace() {
        let longest_ttl = AmbianceKind::ALL
            .into_iter()
            .map(AmbianceKind::base_ttl_days)
            .max()
            .expect("three kinds");
        // The window has to cover the longest ttl a profile can carry, and it is a constant
        // relation, so it is checked at compile time rather than at run time.
        const { assert!(AMBIANCE_WINDOW_DAYS >= 6) };
        assert!(AMBIANCE_WINDOW_DAYS >= longest_ttl);
        // A record lives from the day it was filed until its grace runs out, which is
        // `ANCHOR_GRACE_YEARS` world years. The year length is data, so the window is sized
        // for the longest calendar the generator can produce (400 days, see `climate.rs`),
        // not for the classic 360.
        const { assert!(ANCHOR_WINDOW_DAYS >= ANCHOR_GRACE_YEARS * 400) };
    }

    #[test]
    fn the_basis_point_scale_is_the_one_the_rest_of_the_kernel_uses() {
        assert_eq!(BP_SCALE, crate::military::BP_SCALE);
        assert_eq!(DEFAULT_TICKS_PER_DAY, 24);
    }
}
