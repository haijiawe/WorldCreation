//! The local decision used when no model reply is available.
//!
//! # Why this module exists
//!
//! A world with no sidecar, no network or no budget must still move. Rather than
//! letting every call site invent a placeholder, the fallback is one deterministic
//! function of the same [`ContextView`] the model would have seen, so a being's
//! behaviour degrades in quality but never in *shape*: the simulation receives the
//! same envelope type, the same frozen payload and the same expiry rules.
//!
//! # Boundary
//!
//! * The fallback never claims to be a model: the envelope's
//!   [`world_domain::Source`] is always `LocalFallback`, and that field — not the
//!   identifier prefix, not the payload — is how a consumer tells the two apart.
//! * It draws from `world-rng` under a purpose-scoped key, which means it is
//!   reproducible from the world seed alone and never perturbs the streams the
//!   simulation itself draws from.
//! * It reads no clock: the same `(context, seed, now)` triple always yields the
//!   same intent, on any machine, in any run order.

use world_domain::{BeingIntent, ProposalEnvelope, Source, SystemId, Tick};
use world_rng::{Purpose, RngKey, RngStream};

use crate::context::ContextView;
use crate::proposal::{DEFAULT_EXPIRY_TICKS, assemble, derived_proposal_id};

/// The system identity this crate draws its seed under.
///
/// Registered systems occupy `1..=999`; the AI channel is not a registered
/// system, so it lives above that range and must stay there. `9` is already the
/// shipped consumption system in `world-sim`, and reusing it would make the two
/// systems share every derived draw. `world-sim`'s proposal intake is the other
/// non-registered channel (`1000`), so this one starts at `1001` to keep the two
/// apart in a seed derivation even though both ultimately act on the same world.
pub const SYSTEM_WORLD_AI: SystemId = SystemId::new(1001);

/// Draw index of the being-cognition fallback within its tick.
///
/// Zero: the fallback is the first, and so far only, draw the AI system makes for a
/// subject in a tick.
pub const FALLBACK_DRAW_INDEX: u32 = 0;

/// The intent the fallback picks, uniformly from the context's legal set.
///
/// Exposed separately from [`fallback_proposal`] because it is the part worth
/// testing for uniformity and reproducibility without building envelopes.
///
/// A context with no legal intent has no decision to make; `Idle` is returned
/// because a being must be given *some* legal action, and refusing to plan is worse
/// than doing nothing. In practice the caller never plans such a context.
#[must_use]
pub fn choose_intent(ctx: &ContextView, world_seed: u64, now: Tick) -> BeingIntent {
    if ctx.legal_intents.is_empty() {
        return BeingIntent::Idle;
    }
    let key = RngKey::from_parts(
        world_seed,
        SYSTEM_WORLD_AI.get(),
        ctx.subject.being_id.raw(),
        now.get(),
        Purpose::BeingCognition,
        FALLBACK_DRAW_INDEX,
    );
    let mut stream = RngStream::new(key);
    let bound = u32::try_from(ctx.legal_intents.len()).unwrap_or(u32::MAX);
    match stream.next_u32_below(bound) {
        Ok(index) => ctx.legal_intents[index as usize],
        // `next_u32_below` only fails for a zero bound, which the emptiness check
        // above has already excluded; falling back to the first legal intent keeps
        // the function total rather than panicking on an unreachable branch.
        Err(_) => ctx.legal_intents[0],
    }
}

/// The proposal the world takes when the model cannot answer.
///
/// Same shape as a model proposal, dated by the context's tick, expiring
/// [`DEFAULT_EXPIRY_TICKS`] later, and marked `LocalFallback`. See
/// [`fallback_proposal_with_expiry`].
#[must_use]
pub fn fallback_proposal(ctx: &ContextView, world_seed: u64, now: Tick) -> ProposalEnvelope {
    fallback_proposal_with_expiry(ctx, world_seed, now, DEFAULT_EXPIRY_TICKS)
}

/// The fallback proposal with an explicit expiry, matching the queue's
/// `expiry_ticks` setting.
///
/// # Panics
///
/// Never in practice: the expiry is saturated at [`Tick::MAX`] instead of
/// overflowing, and the payload is the fixed 18-byte form, so envelope
/// construction cannot fail. The `expect` documents that invariant rather than
/// hiding a fallible path.
#[must_use]
pub fn fallback_proposal_with_expiry(
    ctx: &ContextView,
    world_seed: u64,
    now: Tick,
    expiry_ticks: u32,
) -> ProposalEnvelope {
    let intent = choose_intent(ctx, world_seed, now);
    let expires_at_tick = ctx
        .tick
        .checked_add(u64::from(expiry_ticks))
        .unwrap_or(Tick::MAX);
    let proposal_id = derived_proposal_id(ctx, "fallback", intent, "fallback")
        .expect("a blake3-derived identifier is always a legal proposal id");
    assemble(
        ctx,
        proposal_id,
        expires_at_tick,
        intent,
        Source::LocalFallback,
    )
    .expect("a fallback proposal is always a well formed envelope")
}
