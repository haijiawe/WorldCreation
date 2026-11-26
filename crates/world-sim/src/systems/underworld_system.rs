//! `underworld` (id 23): bondage, revolt, gangs, secret societies and their membership.
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::underworld`]. The module owns the two state machines —
//! freedom and identity — and the record codecs; this system decides *which* legal move happens
//! on a tick and writes the fact.
//!
//! It does not store a freedom flag or an identity flag anywhere. [`crate::state::Being`] has no
//! such fields, and adding one would change the snapshot layout — a schema change owned by
//! whoever owns [`world_domain::SchemaVersion`]. Everything is derived from the narrative log
//! over a bounded window: a being's freedom is the *last* servitude fact about it, and its rank
//! inside a society is the last identity fact about the pair.
//!
//! # Why every write goes through the transition tables
//!
//! CAP-055's acceptance is "身份/自由状态转换合法", so the tables are the point of the port, not
//! a helper. Every freedom fact this system writes is preceded by a call to
//! [`crate::underworld::transition`], and every identity fact by a call to
//! [`crate::underworld::identity_transition`]; a move the table refuses is *not written*. That
//! is what makes the following three claims true rather than aspirational:
//!
//! * a being cannot be bonded twice, because `Bonded + Bond` is not an edge;
//! * a being cannot be manumitted and re-bound on the same day, because `Manumitted + Rebind`
//!   needs the protection window to have passed;
//! * a defector never comes back, because `Defected` has no outgoing edge at all.
//!
//! # Order of business in one tick
//!
//! 1. **Leader deaths** — a gang whose leader died this tick loses influence.
//! 2. **Manumission** — a term that has run out ends service.
//! 3. **Revolt** — a bound being with company may rise once a season.
//! 4. **Bonding** — a starving being may accept service.
//! 5. **Founding** — a gang, then a secret society.
//! 6. **Membership** — promotion of initiates, then recruitment of newcomers.
//! 7. **Turf war** — two gangs at one place trade influence.
//! 8. **Exposure** — a society loses secrecy and influence, and its members may defect.
//!
//! Releases come before bonds so a being freed on a tick is not immediately claimed again by the
//! same tick's bonding pass; exposure comes last because defection reads what it wrote.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Beings, gangs and societies are visited in
//! [`std::collections::BTreeMap`] order, candidate lists are sorted before they are truncated,
//! and the only randomness is the system's own [`world_rng`] stream, keyed per being or per
//! place. Every loop is capped, so a crowded world costs the same as an empty one.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::state::WorldState;
use crate::system::{System, SystemContext};
use crate::underworld::{
    self, FreedomMove, Gang, GangCause, GangHit, IdentityFact, IdentityMove, IdentityState,
    Society, SocietyExposed,
};

/// The registry id of the underworld system.
pub const SYSTEM_ID: SystemId = SystemId::new(23);

/// How often the underworld is reviewed: every tick, so a leader's death lands the tick it happens.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// The declared metadata, kept in step with `docs/05-domain-runtime-contracts.md`.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Society, StateLens::Narrative],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// One full basis-point scale, for rolls compared against a `*_BP` probability.
const BP_SCALE: u32 = 10_000;

/// The chance, in basis points, that a being at a society's place is recruited.
pub const RECRUIT_BP: i64 = 2_000;

/// How many local days an initiate serves before it may be promoted.
pub const PROMOTE_DAYS: u32 = 90;

/// The chance, in basis points, that an exposed member defects.
pub const DEFECT_BP: i64 = 3_000;

/// The most identity facts one tick may write.
pub const MAX_IDENTITY_PER_TICK: usize = 2;

/// The most recruitment attempts one tick may consider.
pub const MAX_RECRUITS_PER_TICK: usize = 2;

/// The underworld system.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnderworldSystem;

impl UnderworldSystem {
    /// A new underworld system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for UnderworldSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let bonded_kind = resolve(underworld::bonded_kind())?;
        let freed_kind = resolve(underworld::freed_kind())?;
        let revolt_kind = resolve(underworld::revolt_kind())?;
        let gang_kind = resolve(underworld::gang_kind())?;
        let gang_hit_kind = resolve(underworld::gang_hit_kind())?;
        let society_kind = resolve(underworld::society_kind())?;
        let exposed_kind = resolve(underworld::exposed_kind())?;
        let identity_kind = resolve(underworld::identity_kind())?;

        let day = underworld::day_of(cx.state, now);
        let year = underworld::year_of(cx.state, now);
        let season = underworld::season_of(cx.state, now);
        let ledger = underworld::ledger(cx.state, now);

        let mut deaths: Vec<EntityId> = crate::life::deaths_this_tick(cx.events)
            .iter()
            .map(|event| event.subject())
            .collect();
        deaths.sort_unstable();
        deaths.dedup();

        write_leader_deaths(&deaths, &ledger, &gang_hit_kind, out);
        write_manumissions(cx.state, &ledger, day, &freed_kind, out);
        write_revolts(cx.state, &ledger, day, season, &revolt_kind, out);
        write_bonds(cx.state, &ledger, day, &bonded_kind, out);

        // Founding, recruiting, turf wars and exposures are all quoted per local year, so they
        // are rolled once per local day, on the day's first tick. The arms above run every tick
        // because each is gated by a state transition rather than by a probability: a being who
        // is already bonded cannot be bonded again, and a leader's death is visible in the change
        // window of exactly one tick.
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let mut identity_budget = MAX_IDENTITY_PER_TICK;
        write_foundings(
            cx,
            &ledger,
            day,
            year,
            &gang_kind,
            &society_kind,
            &identity_kind,
            &mut identity_budget,
            out,
        )?;
        write_membership(cx, &ledger, day, &identity_kind, &mut identity_budget, out)?;
        write_turf_wars(cx, &ledger, &gang_hit_kind, out)?;
        write_exposures(
            cx,
            &ledger,
            day,
            &exposed_kind,
            &identity_kind,
            &mut identity_budget,
            out,
        )?;

        Ok(())
    }
}

/// Resolve a fact kind, turning a naming failure into a system error.
fn resolve(source: Result<KindId, world_domain::DomainError>) -> Result<KindId, SystemError> {
    source.map_err(|source| SystemError::InvalidChange {
        system: SYSTEM_ID,
        detail: source.to_string(),
    })
}

/// Push one fact carrying `payload` about `subject`.
fn push(out: &mut ChangeSet, kind: &KindId, subject: EntityId, payload: Vec<u8>) {
    out.push(Mutation::AppendEvent {
        draft: EventDraft::new(kind.clone(), EventActor::System(SYSTEM_ID), subject)
            .with_payload(Payload::new(payload)),
    });
}

/// Draw one basis-point roll from `stream`.
fn draw(stream: &mut world_rng::RngStream) -> Result<u32, SystemError> {
    stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })
}

/// Whether a basis-point roll falls below `probability_bp`.
const fn hits(roll: u32, probability_bp: i64) -> bool {
    (roll as i64) < probability_bp
}

/// A gang whose leader died this tick loses influence.
fn write_leader_deaths(
    deaths: &[EntityId],
    ledger: &underworld::UnderworldLedger,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    let mut written = 0usize;
    for deceased in deaths {
        if written >= underworld::MAX_GANG_HITS_PER_TICK {
            break;
        }
        let Some(gang) = ledger.gang_of_leader(*deceased) else {
            continue;
        };
        let hit = GangHit {
            gang_id: gang.gang_id,
            influence: underworld::clamp_score(
                i64::from(gang.influence) - underworld::LEADER_DEATH_LOSS,
            ),
            cause: GangCause::LeaderDeath,
        };
        push(out, kind, gang.leader, hit.to_payload());
        written += 1;
    }
}

/// End the service of a being whose term has run out.
fn write_manumissions(
    state: &WorldState,
    ledger: &underworld::UnderworldLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    for (being, reason) in underworld::manumission_candidates(state, ledger, day) {
        // The table decides, not the candidate list: a manumission that is not an edge is a
        // bug in the policy, and writing it anyway would break CAP-055's only real promise.
        if underworld::transition(ledger.freedom_state(being), FreedomMove::Manumit, 0).is_none() {
            continue;
        }
        push(
            out,
            kind,
            being,
            underworld::Servitude::release_payload(being, day, reason),
        );
    }
}

/// Let a bound being with company rise.
fn write_revolts(
    state: &WorldState,
    ledger: &underworld::UnderworldLedger,
    day: u32,
    season: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    for being in underworld::revolt_candidates(state, ledger, season) {
        if underworld::transition(ledger.freedom_state(being), FreedomMove::Revolt, 0).is_none() {
            continue;
        }
        push(
            out,
            kind,
            being,
            underworld::Servitude::revolt_payload(being, day),
        );
    }
}

/// Let a starving being accept service.
fn write_bonds(
    state: &WorldState,
    ledger: &underworld::UnderworldLedger,
    day: u32,
    kind: &KindId,
    out: &mut ChangeSet,
) {
    for (being, holder) in underworld::bonding_candidates(state, ledger, day) {
        let current = ledger.freedom_state(being);
        let days = ledger.days_since_manumission(being, day).unwrap_or(0);
        // `Rebind` needs the protection window; `Bond` always can. The table knows which.
        let movement = if current == underworld::FreedomState::Manumitted {
            FreedomMove::Rebind
        } else {
            FreedomMove::Bond
        };
        if underworld::transition(current, movement, days).is_none() {
            continue;
        }
        push(
            out,
            kind,
            being,
            underworld::Servitude::bond_payload(being, holder, day),
        );
    }
}

/// Found a gang and a secret society where the world allows it.
#[allow(clippy::too_many_arguments)]
fn write_foundings(
    cx: &SystemContext<'_>,
    ledger: &underworld::UnderworldLedger,
    day: u32,
    year: u32,
    gang_kind: &KindId,
    society_kind: &KindId,
    identity_kind: &KindId,
    identity_budget: &mut usize,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut founded = 0usize;
    for founder in underworld::gang_founders(cx.state, ledger) {
        if founded >= underworld::MAX_FOUNDINGS_PER_TICK {
            break;
        }
        let Some(record) = cx.state.society.beings.get(&founder) else {
            continue;
        };
        let mut stream = cx.rng.stream(founder, Purpose::Faction);
        let chance = draw(&mut stream)?;
        if !hits(chance, underworld::GANG_FOUND_BP) {
            continue;
        }
        let gang = Gang {
            gang_id: underworld::gang_id_for(year, founder),
            leader: founder,
            location: record.location,
            influence: underworld::GANG_BASE_INFLUENCE,
            day,
        };
        push(out, gang_kind, founder, gang.to_payload());
        founded += 1;
    }

    let mut society_founded = 0usize;
    for founder in underworld::society_founders(cx.state, ledger) {
        if society_founded >= underworld::MAX_FOUNDINGS_PER_TICK {
            break;
        }
        if !cx.state.society.beings.contains_key(&founder) {
            continue;
        }
        let mut stream = cx.rng.stream(founder, Purpose::Religion);
        let chance = draw(&mut stream)?;
        if !hits(chance, underworld::SOCIETY_FOUND_BP) {
            continue;
        }
        let doctrine = stream
            .next_u32_below(u32::from(underworld::DOCTRINE_CODE_MAX) + 1)
            .map_err(|source| SystemError::Rng {
                system: SYSTEM_ID,
                source,
            })?;
        let society = Society {
            society_id: underworld::society_id_for(year, founder),
            leader: founder,
            doctrine: u8::try_from(doctrine).unwrap_or(0),
            influence: underworld::SOCIETY_BASE_INFLUENCE,
            secrecy: underworld::SOCIETY_BASE_SECRECY,
            day,
        };
        push(out, society_kind, founder, society.to_payload());
        society_founded += 1;
        // The founder is the society's leader from the first fact onward.
        if *identity_budget > 0
            && underworld::identity_transition(IdentityState::Outsider, IdentityMove::Lead)
                .is_some()
        {
            let fact = IdentityFact {
                being: founder,
                society_id: society.society_id,
                state: IdentityState::Leader,
                day,
            };
            push(out, identity_kind, founder, fact.to_payload());
            *identity_budget -= 1;
        }
    }
    Ok(())
}

/// Promote the initiates whose service has run long enough, then recruit newcomers.
fn write_membership(
    cx: &SystemContext<'_>,
    ledger: &underworld::UnderworldLedger,
    day: u32,
    kind: &KindId,
    identity_budget: &mut usize,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    for (being, facts) in &ledger.identity {
        if *identity_budget == 0 {
            break;
        }
        let Some(last) = facts.last() else {
            continue;
        };
        if last.state != IdentityState::Initiate {
            continue;
        }
        if day.saturating_sub(last.day) < PROMOTE_DAYS {
            continue;
        }
        if underworld::identity_transition(last.state, IdentityMove::Promote).is_none() {
            continue;
        }
        let fact = IdentityFact {
            being: *being,
            society_id: last.society_id,
            state: IdentityState::Member,
            day,
        };
        push(out, kind, *being, fact.to_payload());
        *identity_budget -= 1;
    }

    let mut recruits = 0usize;
    for society in ledger.societies.values() {
        if recruits >= MAX_RECRUITS_PER_TICK || *identity_budget == 0 {
            break;
        }
        let Some(leader) = cx.state.society.beings.get(&society.leader) else {
            continue;
        };
        if !leader.alive {
            continue;
        }
        let location = leader.location;
        let mut takers: Vec<EntityId> = cx
            .state
            .society
            .beings
            .values()
            .filter(|being| being.alive && being.location == location && being.id != society.leader)
            .map(|being| being.id)
            .collect();
        takers.sort_unstable();
        takers.truncate(MAX_RECRUITS_PER_TICK);
        for taker in takers {
            if recruits >= MAX_RECRUITS_PER_TICK || *identity_budget == 0 {
                break;
            }
            let state = ledger.identity_state(taker, society.society_id);
            if underworld::identity_transition(state, IdentityMove::Recruit).is_none() {
                continue;
            }
            let mut stream = cx.rng.stream(taker, Purpose::Narrative);
            let chance = draw(&mut stream)?;
            if !hits(chance, RECRUIT_BP) {
                continue;
            }
            let fact = IdentityFact {
                being: taker,
                society_id: society.society_id,
                state: IdentityState::Initiate,
                day,
            };
            push(out, kind, taker, fact.to_payload());
            *identity_budget -= 1;
            recruits += 1;
        }
    }
    Ok(())
}

/// Two gangs at one place trade influence.
fn write_turf_wars(
    cx: &SystemContext<'_>,
    ledger: &underworld::UnderworldLedger,
    kind: &KindId,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    let mut written = 0usize;
    for (first_id, second_id) in underworld::turf_war_candidates(ledger) {
        if written + 2 > underworld::MAX_GANG_HITS_PER_TICK {
            break;
        }
        let (Some(first), Some(second)) = (
            ledger.gangs.get(&first_id).copied(),
            ledger.gangs.get(&second_id).copied(),
        ) else {
            continue;
        };
        let mut stream = cx.rng.stream(first.location, Purpose::Conflict);
        let chance = draw(&mut stream)?;
        if !hits(chance, underworld::TURF_WAR_BP) {
            continue;
        }
        for gang in [first, second] {
            let hit = GangHit {
                gang_id: gang.gang_id,
                influence: underworld::clamp_score(
                    i64::from(gang.influence) - underworld::TURF_INFLUENCE_LOSS,
                ),
                cause: GangCause::TurfWar,
            };
            push(out, kind, gang.leader, hit.to_payload());
        }
        written += 2;
    }
    Ok(())
}

/// Expose the societies that are due, and let their members walk away.
#[allow(clippy::too_many_arguments)]
fn write_exposures(
    cx: &SystemContext<'_>,
    ledger: &underworld::UnderworldLedger,
    day: u32,
    kind: &KindId,
    identity_kind: &KindId,
    identity_budget: &mut usize,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    for society_id in underworld::exposure_candidates(ledger) {
        let Some(society) = ledger.societies.get(&society_id).copied() else {
            continue;
        };
        let mut stream = cx.rng.stream(society.leader, Purpose::Conflict);
        let chance = draw(&mut stream)?;
        if !hits(chance, underworld::EXPOSED_BP) {
            continue;
        }
        let exposed = SocietyExposed {
            society_id,
            secrecy: underworld::clamp_score(
                i64::from(society.secrecy) - underworld::EXPOSED_SECRECY_LOSS,
            ),
            influence: underworld::clamp_score(
                i64::from(society.influence) - underworld::EXPOSED_INFLUENCE_LOSS,
            ),
            day,
        };
        push(out, kind, society.leader, exposed.to_payload());

        // An exposure is what makes a member leave: nobody defects from a secret nobody knows.
        let mut members: Vec<EntityId> = ledger
            .identity
            .iter()
            .filter(|(_, facts)| {
                facts
                    .iter()
                    .rev()
                    .find(|fact| fact.society_id == society_id)
                    .is_some_and(|fact| {
                        fact.state == IdentityState::Initiate || fact.state == IdentityState::Member
                    })
            })
            .map(|(being, _)| *being)
            .collect();
        members.sort_unstable();
        for member in members {
            if *identity_budget == 0 {
                break;
            }
            let state = ledger.identity_state(member, society_id);
            if underworld::identity_transition(state, IdentityMove::Defect).is_none() {
                continue;
            }
            let mut stream = cx.rng.stream(member, Purpose::Faction);
            let chance = draw(&mut stream)?;
            if !hits(chance, DEFECT_BP) {
                continue;
            }
            let fact = IdentityFact {
                being: member,
                society_id,
                state: IdentityState::Defected,
                day,
            };
            push(out, identity_kind, member, fact.to_payload());
            *identity_budget -= 1;
        }
    }
    Ok(())
}
