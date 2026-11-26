//! Where the simulation meets the model side (§4.6).
//!
//! Two one-way translations live here, and keeping them in one place is the point:
//!
//! - **outwards**, a [`WorldState`] becomes [`AiContext`]s — a deterministic summary of
//!   the beings the world currently has, one per subject the AI may decide for;
//! - **inwards**, the [`ProposalEnvelope`]s that come back become simulation facts
//!   through [`WorldSession::submit_proposal`].
//!
//! The outwards direction carries one piece of the simulation that is not a description:
//! [`world_sim::subject_fingerprint`]. `world-sim` recomputes that digest when a proposal
//! lands and refuses the proposal when the bytes differ, so the value a decision was made
//! against has to travel with the decision. `world-ai` takes it as
//! [`ContextView::subject_state_hash`] and writes it into the envelope, which is why
//! nothing here has to post-process an envelope: a proposal built from one of these
//! contexts is already anchored to the state it was planned from.

use std::convert::TryFrom;

use world_domain::{BeingIntent, EntityId, ProposalEnvelope, Tick};
use world_sim::{WorldSession, WorldState};
use world_store::SqliteSaveSink;

use world_ai::context::{ContextBeingView, ContextView};

/// One subject's planning context, plus the seed its fallback decisions draw from.
///
/// The seed rides along because [`world_ai::fallback::fallback_proposal`] needs it, and
/// the tick path must be able to fall back without touching the world again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiContext {
    view: ContextView,
    world_seed: u64,
}

impl AiContext {
    /// Builds the context for one subject.
    fn new(view: ContextView, world_seed: u64) -> Self {
        Self { view, world_seed }
    }

    /// The view the request is built from.
    #[must_use]
    pub fn view(&self) -> &ContextView {
        &self.view
    }

    /// The subject this context decides for.
    #[must_use]
    pub fn subject_id(&self) -> EntityId {
        self.view.subject.being_id
    }

    /// The world seed, for the deterministic fallback.
    #[must_use]
    pub fn world_seed(&self) -> u64 {
        self.world_seed
    }

    /// Every subject the AI may decide for this tick, in `EntityId` order.
    ///
    /// Deterministic by construction: the beings live in a `BTreeMap`, so the order does
    /// not depend on insertion history, and nothing here reads a wall clock. `limit`
    /// bounds the work one tick may plan; the caller passes the queue's depth so a plan
    /// can never be built for more subjects than the queue could hold.
    ///
    /// Dead beings are skipped: the model must not be asked what a corpse intends.
    #[must_use]
    pub fn for_world(state: &WorldState, tick: Tick, limit: usize) -> Vec<Self> {
        let world_id = state.meta.world_id;
        let revision = state.meta.revision.get();
        let world_seed = state.meta.world_seed;
        // Calendar errors are not fatal here: a world whose clock cannot place the tick
        // still gets decided for, with hour/day pinned to zero rather than an error the
        // tick path could do nothing about.
        let calendar = state.meta.clock.tick_to_local_datetime(tick).ok();

        let mut contexts = Vec::new();
        for (id, being) in &state.society.beings {
            if contexts.len() >= limit {
                break;
            }
            if !being.alive {
                continue;
            }
            // A live being always has a physical record; a world built by hand might not,
            // and a subject the simulation cannot fingerprint can never accept a proposal,
            // so it is left out rather than asked about and refused.
            let Some(subject_state_hash) = world_sim::subject_fingerprint(state, *id) else {
                continue;
            };

            let location_name = state
                .physical
                .locations
                .get(&being.location)
                .map_or_else(String::new, |location| location.name.clone());
            let nearby_beings = state
                .society
                .beings
                .values()
                .filter(|other| other.alive && other.id != *id && other.location == being.location)
                .count();
            let nearby_beings = u8::try_from(nearby_beings).unwrap_or(u8::MAX);

            let subject = ContextBeingView {
                being_id: *id,
                name: being.name.clone(),
                location_name,
                hunger_bp: being.hunger.get(),
                energy_bp: being.energy.get(),
                alive: being.alive,
                hour: calendar.as_ref().map_or(0, |local| local.hour),
                day_of_year: calendar.as_ref().map_or(0, |local| local.day_of_year),
                nearby_beings,
            };

            contexts.push(Self::new(
                ContextView {
                    world_id,
                    tick,
                    revision,
                    subject_state_hash,
                    subject,
                    legal_intents: BeingIntent::ALL.to_vec(),
                },
                world_seed,
            ));
        }

        contexts
    }
}

/// What one call to [`submit_candidates`] did to the session.
///
/// `submitted` is the sum of the three outcomes, not the number of envelopes handed in: a
/// session that refuses a proposal outright (a closed session, say) never records a
/// decision, and that envelope is not a submission. Deriving `submitted` from the
/// session's own deltas keeps `accepted + rejected + expired == submitted` true by
/// construction, which is the invariant the status counters are read against.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Submission {
    /// Proposals the simulation decided on this call.
    pub submitted: u32,
    /// Proposals the simulation applied.
    pub accepted: u32,
    /// Proposals the simulation refused for a reason other than staleness.
    pub rejected: u32,
    /// Proposals that arrived after their expiry tick.
    pub expired: u32,
}

/// Hands candidate proposals to the simulation and reports what it decided.
///
/// The counts are the session's counter deltas rather than a re-derivation of its
/// decision: the session is the authority on what happened, including the case where the
/// same `proposal_id` was already decided and therefore counted once.
#[must_use]
pub fn submit_candidates(
    session: &mut WorldSession<SqliteSaveSink>,
    candidates: &[ProposalEnvelope],
) -> Submission {
    let applied_before = session.proposals_applied();
    let rejected_before = session.proposals_rejected();
    let expired_before = session.proposals_expired();

    for candidate in candidates {
        // A session-level refusal is not this module's error to report: the proposal simply
        // did not become a fact, and the counter deltas tell the truth about it.
        let _ = session.submit_proposal(candidate.clone());
    }

    let accepted = session.proposals_applied().saturating_sub(applied_before);
    let rejected = session.proposals_rejected().saturating_sub(rejected_before);
    let expired = session.proposals_expired().saturating_sub(expired_before);

    Submission {
        submitted: narrow(accepted.saturating_add(rejected).saturating_add(expired)),
        accepted: narrow(accepted),
        rejected: narrow(rejected),
        expired: narrow(expired),
    }
}

/// A session counter as a report field.
fn narrow(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    use world_ai::context::ContextBeingView;
    use world_ai::fallback::fallback_proposal;
    use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Revision, Tick, WorldId};
    use world_sim::state::{Being, Location, Region, WorldMeta, default_clock};

    fn world() -> WorldId {
        WorldId::from_bytes([0x42; 16])
    }

    fn entity(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("fixture entity ids are valid")
    }

    fn fixture() -> WorldState {
        let mut state = WorldState {
            meta: WorldMeta {
                world_id: world(),
                world_seed: 11,
                name: "Testworld".to_string(),
                tick: Tick::new(2_500),
                revision: Revision::new(7),
                clock: default_clock(),
                ..WorldMeta::default()
            },
            ..WorldState::default()
        };

        let region = entity(EntityKind::Region, 1);
        state.physical.regions.insert(
            region,
            Region {
                id: region,
                name: "Lowlands".to_string(),
                climate_code: 3,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            },
        );
        let camp = entity(EntityKind::Location, 1);
        state.physical.locations.insert(
            camp,
            Location {
                id: camp,
                region,
                name: "River Camp".to_string(),
                food_stock: Grams::new(500),
                food_capacity: Grams::new(800),
                regen_per_tick: Grams::new(5),
            },
        );

        for (counter, name, hunger, energy, alive) in [
            (1_u128, "Ayla", 900_i32, 8_000_i32, true),
            (2, "Borin", 1_200, 7_500, true),
            (3, "Doran", 9_000, 100, false),
        ] {
            let id = entity(EntityKind::Being, counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: name.to_string(),
                    location: camp,
                    hunger: BasisPoints::new(hunger),
                    energy: BasisPoints::new(energy),
                    alive,
                },
            );
        }

        state
    }

    #[test]
    fn contexts_cover_live_beings_in_id_order_and_skip_the_dead() {
        let state = fixture();
        let contexts = AiContext::for_world(&state, Tick::new(2_500), 8);

        let subjects: Vec<EntityId> = contexts.iter().map(AiContext::subject_id).collect();
        assert_eq!(
            subjects,
            vec![entity(EntityKind::Being, 1), entity(EntityKind::Being, 2)],
            "contexts must be the live beings, in id order"
        );
        assert_eq!(contexts[0].view().subject.name, "Ayla");
        assert_eq!(contexts[0].view().subject.location_name, "River Camp");
        assert_eq!(contexts[0].view().subject.hunger_bp, 900);
        assert_eq!(
            contexts[0].view().subject.nearby_beings,
            1,
            "the other live being shares the location; the dead one does not count"
        );
        assert_eq!(contexts[0].world_seed(), 11);
        assert_eq!(contexts[0].view().revision, 7);
        assert_eq!(
            contexts[0].view().legal_intents.len(),
            BeingIntent::ALL.len()
        );
    }

    #[test]
    fn contexts_are_deterministic_and_bounded_by_the_limit() {
        let state = fixture();
        let first = AiContext::for_world(&state, Tick::new(2_500), 8);
        let again = AiContext::for_world(&state, Tick::new(2_500), 8);
        assert_eq!(
            first, again,
            "the same state must produce the same contexts"
        );

        let bounded = AiContext::for_world(&state, Tick::new(2_500), 1);
        assert_eq!(bounded.len(), 1, "the limit must cap the plan");
    }

    #[test]
    fn a_context_carries_the_fingerprint_the_simulation_will_compare() {
        let state = fixture();
        let context = AiContext::for_world(&state, Tick::new(2_500), 8)
            .into_iter()
            .next()
            .expect("the fixture has a live being");

        let expected = world_sim::subject_fingerprint(&state, context.subject_id())
            .expect("the subject exists");
        assert_eq!(
            context.view().subject_state_hash,
            expected,
            "a context must carry the simulation's causal fingerprint, not a view digest"
        );
    }

    #[test]
    fn a_fallback_proposal_lands_against_the_state_it_was_planned_from() {
        let state = fixture();
        let context = AiContext::for_world(&state, Tick::new(2_500), 8)
            .into_iter()
            .next()
            .expect("the fixture has a live being");
        let proposal = fallback_proposal(context.view(), context.world_seed(), Tick::new(2_500));

        assert_eq!(
            proposal.context_hash().as_bytes(),
            &context.view().subject_state_hash,
            "world-ai must write the simulation fingerprint into the envelope"
        );
        assert_eq!(
            Some(proposal.context_hash().as_bytes()),
            world_sim::subject_fingerprint(&state, context.subject_id()).as_ref(),
            "which is exactly what the simulation compares the envelope against"
        );
        assert_eq!(
            proposal.source(),
            world_domain::Source::LocalFallback,
            "a fallback decision must say so"
        );
    }

    #[test]
    fn a_context_reports_its_seed_for_the_fallback() {
        let view = ContextView {
            world_id: world(),
            tick: Tick::new(2_500),
            revision: 7,
            subject_state_hash: [3u8; 32],
            subject: ContextBeingView {
                being_id: entity(EntityKind::Being, 1),
                name: "Ayla".to_string(),
                location_name: "River Camp".to_string(),
                hunger_bp: 900,
                energy_bp: 8_000,
                alive: true,
                hour: 4,
                day_of_year: 104,
                nearby_beings: 0,
            },
            legal_intents: BeingIntent::ALL.to_vec(),
        };
        let context = AiContext::new(view, 11);
        assert_eq!(context.world_seed(), 11);
        assert_eq!(context.view().subject.hour, 4);
    }
}
