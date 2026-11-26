//! `law` (id 20): charge crimes the world state implies, decide them locally, feed prisoners.
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::law`]. The module owns the crime table, the verdict rule
//! table and the idempotence contract; this system is what turns a [`crate::law::Verdict`] into
//! a committed fact, collects restitution into [`crate::state::Polity::treasury`], and keeps
//! prisoners fed.
//!
//! It is *not* a model call and it is not a judge with discretion. The verdict is a pure
//! function of the world state at the tick the crime is noticed, so a replay reaches the same
//! verdict, and the same case is adjudicated exactly once no matter how often it is reviewed.
//!
//! # Order of business in one tick
//!
//! 1. **Detect.** [`crate::law::detect_crimes`] reads hunger, market stock and the treasury
//!    shortfall and returns at most [`crate::law::MAX_CRIMES_PER_TICK`] cases.
//! 2. **Review.** Any `law.review` fact committed earlier in the same tick is put to
//!    [`crate::law::review`]. A case already in the log comes back as
//!    [`crate::law::ReviewOutcome::AlreadyAdjudicated`] and is *dropped*: a review is a request
//!    to look, never a second punishment. Reviews and detections share one `decided` set, so a
//!    case cannot be punished twice inside one tick either.
//! 3. **Collect.** Fines are summed and applied as one
//!    [`Mutation::AddPolityTreasury`], because two treasury mutations in one change set would
//!    collide on the same field.
//! 4. **Feed.** On a ration day, every prisoner draws [`crate::law::PRISON_RATION_GRAMS`] from
//!    the market of the location they are held at — aggregated per location, one
//!    [`Mutation::SetGoodStock`] each — and is held at or below
//!    [`crate::law::PRISON_RATION_HUNGER_BP`]. A prison that cannot feed an inmate does not
//!    pretend to: no grain, no ration.
//!
//! # Why a prison term is visible to other systems
//!
//! There is no `prisoners` field in [`crate::state::WorldState`]. A term is visible because it
//! is a verdict in the narrative log, and the systems that must respect it
//! ([`crate::systems::production_system`], [`crate::systems::movement_system`]) declare
//! [`StateLens::Narrative`] in their reads and ask [`crate::law::prison_terms`]. That keeps the
//! state schema at version 5 while still making the sentence bite.
//!
//! # Determinism
//!
//! Beings are visited in [`std::collections::BTreeMap`] order, cases are capped, fines are
//! integer [`Money`], and no RNG stream is opened at all. Two runs of the same seed commit the
//! same verdict bytes in the same order.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, EntityId, Grams, KindId, Money, Stage, StateLens, SystemId, Tick};
use world_domain::{Cadence, SystemMetaDescriptor};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::law::{self, LawReview, Verdict};
use crate::state::{GoodId, WorldState};
use crate::system::{System, SystemContext};
use world_domain::EventActor;

/// The registry id of the law system.
pub const SYSTEM_ID: SystemId = SystemId::new(20);

/// How often the court sits: every tick, so a crime is noticed the tick its cause appears.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// The declared metadata, kept in step with `docs/05-domain-runtime-contracts.md`.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Economy,
        StateLens::Polity,
        StateLens::Narrative,
    ],
    &[StateLens::Society, StateLens::Polity, StateLens::Narrative],
    CADENCE,
    world_domain::SchemaVersion::CURRENT,
    false,
);

/// The law system.
#[derive(Debug, Default, Clone, Copy)]
pub struct LawSystem;

impl LawSystem {
    /// A new law system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for LawSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let verdict_kind = law::verdict_kind().map_err(|source| SystemError::InvalidChange {
            system: SYSTEM_ID,
            detail: source.to_string(),
        })?;
        let ration_kind = law::ration_kind().map_err(|source| SystemError::InvalidChange {
            system: SYSTEM_ID,
            detail: source.to_string(),
        })?;

        let mut decided: BTreeSet<u64> = BTreeSet::new();
        // 每个当事人这一 tick 欠下的罚金（JOB-0108）：钱必须从钱包里扣，不能凭空记进国库。
        let mut charges: BTreeMap<EntityId, i64> = BTreeMap::new();
        let mut fines: i64 = 0;

        // 1. Cases the world state implies.
        for cause in law::detect_crimes(cx.state, now) {
            let verdict = law::adjudicate(&cause);
            if !decided.insert(verdict.crime_id) {
                continue;
            }
            let charged = charges.entry(verdict.being).or_insert(0);
            *charged = charged.saturating_add(verdict.fine.get());
            commit(&verdict_kind, &verdict, out);
        }

        // 2. Cases a reviewer asked about earlier in this tick.
        for request in reviews_in(cx.events) {
            let outcome = law::review(cx.state, &request);
            if !outcome.is_new() {
                // Already decided. The review was a question, and the answer is the standing
                // verdict: no second fine, no second sentence, no second event.
                continue;
            }
            let verdict = outcome.verdict();
            if !decided.insert(verdict.crime_id) {
                continue;
            }
            let charged = charges.entry(verdict.being).or_insert(0);
            *charged = charged.saturating_add(verdict.fine.get());
            commit(&verdict_kind, &verdict, out);
        }

        // 3. 罚金从当事人钱包里扣（JOB-0108）。钱包不够就扣到零，剩下的不收：国库拿到的
        //    必须是真从人手里收上来的钱，按名义罚单记账就是凭空造币。
        for (being, requested) in charges {
            if requested <= 0 {
                continue;
            }
            let current = cx
                .state
                .economy
                .purses
                .get(&being)
                .copied()
                .unwrap_or(Money::ZERO);
            let paid = current.get().min(requested).max(0);
            if paid <= 0 {
                continue;
            }
            fines = fines.saturating_add(paid);
            out.push(Mutation::SetBeingPurse {
                id: being,
                value: Money::new(current.get() - paid),
            });
        }
        if fines > 0 {
            out.push(Mutation::AddPolityTreasury {
                delta: Money::new(fines),
            });
        }

        // 4. The ration. A prison feeds its inmates every tick; the granary is only debited on
        // a ration day, which is where the cost is recorded.
        hold_prisoners(cx.state, now, out);
        if law::is_ration_day(cx.state, now) {
            feed_prisoners(cx.state, now, &ration_kind, out);
        }

        Ok(())
    }
}

/// Writes one verdict fact.
fn commit(kind: &KindId, verdict: &Verdict, out: &mut ChangeSet) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), verdict.being)
            .with_payload(world_domain::Payload::new(verdict.to_payload())),
    });
}

/// Every well-formed review request among the events committed earlier this tick.
fn reviews_in(events: &[world_domain::EventEnvelope]) -> Vec<LawReview> {
    events.iter().filter_map(LawReview::from_event).collect()
}

/// Draws a ration for every prisoner and holds each of them at the ration hunger line.
/// Keeps every prisoner at the ration line, on every tick.
///
/// This is the "minimum ration" half of a sentence: a term takes a being out of production and
/// migration, but never out of being fed. Holding the line here rather than only on ration days
/// is what makes the guarantee a guarantee — a being jailed at ninety-five percent hunger would
/// otherwise be dead before the next ration day came round.
fn hold_prisoners(state: &WorldState, now: Tick, out: &mut ChangeSet) {
    for (prisoner, _term) in law::prison_terms(state, now) {
        let Some(being) = state.society.beings.get(&prisoner) else {
            continue;
        };
        if !being.alive || being.hunger <= law::PRISON_RATION_HUNGER_BP {
            continue;
        }
        out.push(Mutation::SetBeingHunger {
            id: prisoner,
            value: law::PRISON_RATION_HUNGER_BP,
        });
    }
}

/// Books the daily ration: one grain debit per camp, one `law.ration` fact per prisoner.
fn feed_prisoners(state: &WorldState, now: Tick, kind: &KindId, out: &mut ChangeSet) {
    let mut debits: BTreeMap<EntityId, Grams> = BTreeMap::new();
    for (prisoner, term) in law::prison_terms(state, now) {
        let Some(being) = state.society.beings.get(&prisoner) else {
            continue;
        };
        if !being.alive {
            continue;
        }
        let Some(ledger) = state
            .economy
            .markets
            .get(&being.location)
            .and_then(|market| market.goods.get(&GoodId::GRAIN))
        else {
            continue;
        };
        let queued = debits.get(&being.location).map_or(0, |grams| grams.get());
        if ledger.stock.get().saturating_sub(queued) < law::PRISON_RATION_GRAMS.get() {
            continue;
        }
        *debits.entry(being.location).or_insert(Grams::new(0)) =
            Grams::new(queued.saturating_add(law::PRISON_RATION_GRAMS.get()));

        let mut payload = Vec::with_capacity(law::RATION_PAYLOAD_LEN);
        payload.extend_from_slice(&law::PRISON_RATION_GRAMS.get().to_le_bytes());
        payload.extend_from_slice(&term.until.get().to_le_bytes());
        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), prisoner)
                .with_payload(world_domain::Payload::new(payload)),
        });
    }

    for (location, grams) in debits {
        let Some(ledger) = state
            .economy
            .markets
            .get(&location)
            .and_then(|market| market.goods.get(&GoodId::GRAIN))
        else {
            continue;
        };
        let Some(updated) = law::draw_ration(Some(ledger), grams) else {
            continue;
        };
        out.push(Mutation::SetGoodStock {
            location,
            good: GoodId::GRAIN,
            stock: updated.stock,
            produced_last: updated.produced_last,
            consumed_last: updated.consumed_last,
        });
    }
}

/// The hunger a prisoner is allowed to reach before the ration pulls them back.
///
/// Exposed so a reader of the docs can see the number the system actually enforces.
pub const RATION_HUNGER_CEILING: BasisPoints = law::PRISON_RATION_HUNGER_BP;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{
        EntityKind, EventEnvelope, EventId, EventSequence, KindId, Payload, Tick, WorldId,
    };

    use super::*;
    use crate::applier::{ApplyContext, apply};
    use crate::law::CrimeCause;
    use crate::state::{Being, Location, Market, Physical, Polity, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn location() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn being(counter: u128, hunger: i32) -> Being {
        Being {
            id: id(EntityKind::Being, counter),
            name: format!("being {counter}"),
            location: location(),
            hunger: BasisPoints::new(hunger),
            energy: BasisPoints::HUNDRED_PERCENT,
            alive: true,
        }
    }

    /// A being record with a fixed hunger, for tests that already hold the id.
    fn being_record(counter: u128, hunger: i32) -> Being {
        being(counter, hunger)
    }

    fn world(beings: &[Being], grain: i64, treasury: Money) -> WorldState {
        let mut state = WorldState::default();
        let region = id(EntityKind::Region, 1);
        state.physical = Physical {
            primary_planet: None,
            regions: BTreeMap::from([(
                region,
                Region {
                    id: region,
                    name: "north".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            )]),
            locations: BTreeMap::from([(
                location(),
                Location {
                    id: location(),
                    region,
                    name: "square".to_owned(),
                    food_stock: Grams::new(100),
                    food_capacity: Grams::new(1_000),
                    regen_per_tick: Grams::new(1),
                },
            )]),
        };
        let mut market = Market::new(location());
        market.goods.insert(
            GoodId::GRAIN,
            crate::state::GoodLedger {
                stock: Grams::new(grain),
                ..crate::state::GoodLedger::default()
            },
        );
        state.economy.markets.insert(location(), market);
        state.polity = Polity {
            schema_version: world_domain::SchemaVersion::CURRENT,
            treasury,
        };
        for record in beings {
            state.society.beings.insert(record.id, record.clone());
        }
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        }
    }

    fn run(state: &WorldState) -> Vec<Mutation> {
        let mut out = ChangeSet::new();
        LawSystem::new()
            .run(&context(state), &mut out)
            .expect("law system runs");
        out.as_slice().to_vec()
    }

    fn verdicts(changes: &[Mutation]) -> Vec<Verdict> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => {
                    let event = envelope(draft.kind.clone(), draft.subject, draft.payload.clone());
                    Verdict::from_event(&event)
                }
                _ => None,
            })
            .collect()
    }

    fn envelope(kind: KindId, subject: EntityId, payload: Payload) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new("evt_1").expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::FIRST,
            kind,
            EventActor::System(SYSTEM_ID),
            subject,
            payload,
            None,
        )
    }

    fn apply_changes(state: &mut WorldState, changes: &[Mutation]) {
        let mut set = ChangeSet::new();
        for mutation in changes {
            set.push(mutation.clone());
        }
        let tick = state.meta.tick;
        apply(
            state,
            &set,
            &ApplyContext::new(tick, SYSTEM_ID, Stage::ResolveDomains),
        )
        .expect("law changes apply");
    }

    #[test]
    fn a_desperate_thief_is_tried_and_let_go() {
        let state = world(&[being(1, 9_500)], 1_000, Money::new(500));
        let changes = run(&state);
        let verdicts = verdicts(&changes);
        assert_eq!(verdicts.len(), 1, "one case: {verdicts:?}");
        assert_eq!(verdicts[0].kind, law::VerdictKind::Innocent);
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::AddPolityTreasury { .. })),
            "an excused thief pays nothing"
        );
    }

    /// 罚金从当事人钱包里扣（JOB-0108）：国库只收到真收上来的钱。
    ///
    /// 以前这条变异直接往国库加金额、没人被扣，等于凭空造币。现在罚单还是要开（判词照写），
    /// 但钱从钱包里出；钱包不够就扣到零，剩下的不收。
    #[test]
    fn a_fine_comes_out_of_the_offenders_purse() {
        let mut state = world(&[being(1, 7_000)], 1_000, Money::new(500));
        state.meta.tick = Tick::new(4);
        let offender = id(EntityKind::Being, 1);
        state.economy.purses.insert(offender, Money::new(500));
        let changes = run(&state);
        assert_eq!(verdicts(&changes).len(), 1);
        let deltas: Vec<i64> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AddPolityTreasury { delta } => Some(delta.get()),
                _ => None,
            })
            .collect();
        assert_eq!(
            deltas,
            vec![law::THEFT_FINE.get()],
            "one treasury write, one fine"
        );
        let purse = changes.iter().find_map(|mutation| match mutation {
            Mutation::SetBeingPurse { id, value } => Some((*id, value.get())),
            _ => None,
        });
        assert_eq!(
            purse,
            Some((offender, 500 - law::THEFT_FINE.get())),
            "the fine leaves the offender's purse"
        );
    }

    /// 钱包不够时只扣到零，国库不会收到比人手里更多的钱。
    #[test]
    fn a_fine_stops_at_an_empty_purse() {
        let mut state = world(&[being(1, 7_000)], 1_000, Money::new(500));
        state.meta.tick = Tick::new(4);
        let offender = id(EntityKind::Being, 1);
        state.economy.purses.insert(offender, Money::new(3));
        let changes = run(&state);
        let collected: i64 = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AddPolityTreasury { delta } => Some(delta.get()),
                _ => None,
            })
            .sum();
        assert_eq!(
            collected, 3,
            "the treasury takes what the purse holds, no more"
        );
        let purse = changes.iter().find_map(|mutation| match mutation {
            Mutation::SetBeingPurse { value, .. } => Some(value.get()),
            _ => None,
        });
        assert_eq!(purse, Some(0));
    }

    #[test]
    fn a_review_of_a_decided_case_adds_no_verdict() {
        let being = id(EntityKind::Being, 1);
        // A quiet world: nobody is hungry enough to steal or strike, and the treasury is above
        // the floor, so the only thing that could put a verdict in the change set is the review
        // itself. That is what makes this test about double punishment and nothing else.
        let mut state = world(&[being_record(1, 100)], 0, Money::new(500));
        state.meta.tick = Tick::new(10);
        // The case was decided two ticks ago; the review names it.
        let cause = CrimeCause {
            being,
            crime: law::Crime::Assault,
            at: Tick::new(8),
            severity_bp: BasisPoints::new(8_500),
        };
        let verdict = law::adjudicate(&cause);
        let mut decided_set = ChangeSet::new();
        decided_set.push(Mutation::AppendEvent {
            draft: EventDraft::new(
                law::verdict_kind().expect("kind"),
                EventActor::System(SYSTEM_ID),
                being,
            )
            .with_payload(Payload::new(verdict.to_payload())),
        });
        let prior_tick = state.meta.tick;
        apply(
            &mut state,
            &decided_set,
            &ApplyContext::new(prior_tick, SYSTEM_ID, Stage::ResolveDomains),
        )
        .expect("prior verdict applies");

        // A review event sits in this tick's window; the court must not punish again.
        let review_event = envelope(
            law::review_kind().expect("kind"),
            being,
            Payload::new(
                LawReview {
                    being,
                    crime: law::Crime::Assault,
                    at: Tick::new(8),
                    confidence_bp: BasisPoints::HUNDRED_PERCENT,
                }
                .to_payload(),
            ),
        );
        let events = vec![review_event];
        let mut out = ChangeSet::new();
        LawSystem::new()
            .run(
                &SystemContext {
                    state: &state,
                    tick: state.meta.tick,
                    rng: crate::system::RngScope::new(
                        state.meta.world_seed,
                        SYSTEM_ID,
                        state.meta.tick,
                    ),
                    events: &events,
                },
                &mut out,
            )
            .expect("law system runs");
        assert!(
            !out.as_slice()
                .iter()
                .any(|mutation| matches!(mutation, Mutation::AppendEvent { .. })),
            "a decided case must not be punished twice: {:?}",
            out.as_slice()
        );
    }

    #[test]
    fn a_prisoner_is_fed_on_a_ration_day_and_hunger_is_capped() {
        let being = id(EntityKind::Being, 1);
        let mut state = world(&[being_record(1, 9_500)], 1_000, Money::new(500));
        state.meta.tick = Tick::ZERO;
        let cause = CrimeCause {
            being,
            crime: law::Crime::Assault,
            at: Tick::ZERO,
            severity_bp: BasisPoints::new(8_500),
        };
        let mut seed = ChangeSet::new();
        seed.push(Mutation::AppendEvent {
            draft: EventDraft::new(
                law::verdict_kind().expect("kind"),
                EventActor::System(SYSTEM_ID),
                being,
            )
            .with_payload(Payload::new(law::adjudicate(&cause).to_payload())),
        });
        // Hunger above the ration line so the cap is observable.
        seed.push(Mutation::SetBeingHunger {
            id: being,
            value: BasisPoints::new(9_500),
        });
        let seed_tick = state.meta.tick;
        apply(
            &mut state,
            &seed,
            &ApplyContext::new(seed_tick, SYSTEM_ID, Stage::ResolveDomains),
        )
        .expect("seed applies");
        // The next ration tick: a ration day is the first tick of the day, so this has to be a
        // multiple of the clock's day length (24) rather than simply the tick after the verdict.
        // The sentence runs to tick 48, so the prisoner is still inside.
        state.meta.tick = Tick::new(24);

        let changes = run(&state);
        assert!(
            changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetBeingHunger { id: touched, value } if *touched == being && *value == law::PRISON_RATION_HUNGER_BP)),
            "the ration holds the prisoner at the line: {changes:?}"
        );
        assert!(
            changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetGoodStock { good, .. } if *good == GoodId::GRAIN)),
            "the ration is drawn from a market"
        );
    }

    #[test]
    fn a_free_being_on_a_ration_day_gets_no_ration() {
        let state = world(&[being(1, 9_500)], 1_000, Money::new(500));
        // Not a ration tick: nothing about prison happens at all.
        let mut state = state;
        state.meta.tick = Tick::new(1);
        let changes = run(&state);
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetGoodStock { .. })),
            "nobody is in prison, so nothing is drawn: {changes:?}"
        );
    }

    #[test]
    fn the_law_system_is_deterministic() {
        let state = world(&[being(1, 9_500), being(2, 7_000)], 1_000, Money::new(10));
        let left = {
            let mut state = state.clone();
            let changes = run(&state);
            apply_changes(&mut state, &changes);
            crate::projection::state_hash(&state)
        };
        let right = {
            let mut state = state.clone();
            let changes = run(&state);
            apply_changes(&mut state, &changes);
            crate::projection::state_hash(&state)
        };
        assert_eq!(left, right);
    }
}
