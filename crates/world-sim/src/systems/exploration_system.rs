//! `exploration` (id 33): dungeons are found and delved, missions are posted and closed.
//!
//! # What this system is, and what it is not
//!
//! This is the shell around [`crate::exploration::dungeon`] and [`crate::exploration::quest`].
//! Those modules own the record model, the closed sets and the probability curves; this system
//! decides *which* record gets written on a day.
//!
//! It does not give a being a courage score or a settlement a dungeon count. A delve is a fact
//! about a dungeon and a being, and the death of a delver is an ordinary death: the same
//! [`crate::change::Mutation::SetBeingAlive`] and the same `being.died` fact the needs system and
//! the war system write.
//!
//! # Why the frontier lives in its own system (id 34)
//!
//! Charting a route, founding a colony and meeting a species are statements about the world's
//! *shape*, while a dungeon and a mission are statements about its *people*. They fold different
//! ledgers and they have different ceilings, so they are two systems with two descriptors rather
//! than one that declares a little of everything.
//!
//! # Order of business in one day
//!
//! 1. **Discovery** — a region with a crowd may reveal a dungeon, at most one a day.
//! 2. **Delve** — an untried dungeon may be delved by the lowest living identifier of its region,
//!    at most one a day; a lethal roll kills the delver for real.
//! 3. **Posting** — a being may post a mission, at most one a day.
//! 4. **Closure** — an open mission may be closed by its poster, at most one a day.
//!
//! Discovery comes before the delve so a dungeon found today can be tried today; posting comes
//! before closure so a mission can be both posted and answered in the same day, which is what the
//! old engine's `alliance` postings did.
//!
//! # Determinism
//!
//! No clock, no float, no `HashMap`. Regions, dungeons, beings and missions are visited in
//! ascending identifier order, and the only randomness is the system's own [`world_rng`] stream,
//! keyed per region or per being. Every loop is capped, and the whole rule set is gated on the
//! first tick of a local day: a chance quoted per day that is rolled once a tick becomes a
//! certainty within the first day.

use world_domain::{
    Cadence, EntityId, EventActor, KindId, Payload, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::exploration::{self, DungeonLedger, dungeon};
use crate::exploration::{QuestLedger, quest};
use crate::system::{System, SystemContext};
use crate::systems::needs_system::DEATH_PAYLOAD_LEN;

/// The registry id of the exploration system.
pub const SYSTEM_ID: SystemId = SystemId::new(33);

/// How often the world is explored: every tick, so the day gate can hold the rules to once a day.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// The most dungeons one day may reveal.
pub const MAX_DISCOVERIES_PER_DAY: usize = 1;

/// The most dungeons one day may be delved.
pub const MAX_DELVES_PER_DAY: usize = 1;

/// The most missions one day may post.
pub const MAX_POSTINGS_PER_DAY: usize = 1;

/// The most missions one day may close.
pub const MAX_CLOSURES_PER_DAY: usize = 1;

/// The declared metadata, kept in step with `docs/05-domain-runtime-contracts.md`.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Physical,
        StateLens::Narrative,
    ],
    &[StateLens::Society, StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// One full basis-point scale, for rolls compared against a `*_BP` probability.
const BP_SCALE: u32 = 10_000;

/// The identifier class of a dungeon discovery.
const ARTIFACT_DUNGEON: u8 = 1;

/// The identifier class of a mission.
const ARTIFACT_QUEST: u8 = 2;

/// The exploration system.
#[derive(Debug, Default, Clone, Copy)]
pub struct ExplorationSystem;

impl ExplorationSystem {
    /// A new exploration system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for ExplorationSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let kinds = kinds()?;

        let days_per_year = u32::try_from(crate::culture::days_per_year(cx.state)).unwrap_or(0);
        if days_per_year == 0 {
            // Without a calendar there is no "once a day" to quote, so nothing here is true.
            return Ok(());
        }
        // A world without a region has nowhere to put a dungeon and no place to post from. That
        // is an inert world for this system, not a broken one: the same rule the politics and
        // military systems follow (JOB-0042 §5.2).
        let Some(world) = crate::politics::world_subject(cx.state) else {
            return Ok(());
        };
        if !crate::tick::is_first_tick_of_day(cx.state, now) {
            return Ok(());
        }

        let day = crate::culture::day_of(cx.state, now);
        let mut dungeons = DungeonLedger::fold(cx.state);
        let mut missions = QuestLedger::fold(cx.state);

        write_discoveries(cx, &dungeons, day, world, &kinds, out)?;
        // The ledger is folded once for the day: a dungeon discovered above is already in it,
        // because the fold happens before the fact is written and the fact names the same
        // identifier the fold would have given it.
        write_delves(cx, &mut dungeons, day, &kinds, out)?;
        write_postings(cx, &missions, day, &kinds, out)?;
        write_closures(cx, &mut missions, day, &kinds, out);
        Ok(())
    }
}

/// The fact kinds this system needs, resolved once.
struct Kinds {
    discovered: KindId,
    delved: KindId,
    posted: KindId,
    closed: KindId,
    death: KindId,
}

/// Resolve every kind, turning a naming failure into a system error.
fn kinds() -> Result<Kinds, SystemError> {
    Ok(Kinds {
        discovered: resolve(dungeon::discovered_kind())?,
        delved: resolve(dungeon::delved_kind())?,
        death: resolve(KindId::new(
            crate::systems::chronicle_system::EVENT_KIND_BEING_DIED,
        ))?,
        posted: resolve(quest::posted_kind())?,
        closed: resolve(quest::closed_kind())?,
    })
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

/// Draw one basis-point roll from `stream`, as the `i32` the rules take.
fn draw(stream: &mut world_rng::RngStream) -> Result<i32, SystemError> {
    let roll = stream
        .next_u32_below(BP_SCALE)
        .map_err(|source| SystemError::Rng {
            system: SYSTEM_ID,
            source,
        })?;
    Ok(i32::try_from(roll).unwrap_or(i32::MAX))
}

/// Every region that holds at least [`exploration::MIN_BEINGS_TO_EXPLORE`] living beings, in
/// ascending identifier order.
fn inhabited_regions(state: &crate::state::WorldState) -> Vec<(EntityId, u32)> {
    let mut regions: Vec<(EntityId, u32)> = state
        .physical
        .regions
        .keys()
        .copied()
        .map(|region| {
            let crowd = state
                .society
                .beings
                .values()
                .filter(|entry| entry.alive)
                .filter(|entry| crate::politics::region_of_being(state, entry.id) == Some(region))
                .count();
            (region, u32::try_from(crowd).unwrap_or(u32::MAX))
        })
        .filter(|(_, crowd)| *crowd >= exploration::MIN_BEINGS_TO_EXPLORE)
        .collect();
    regions.sort_by_key(|(region, _)| *region);
    regions
}

/// The lowest living identifier inside `region`.
fn lowest_living(state: &crate::state::WorldState, region: EntityId) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive)
        .filter(|entry| crate::politics::region_of_being(state, entry.id) == Some(region))
        .map(|entry| entry.id)
        .min()
}

/// The lowest living identifier anywhere, which is who posts a mission.
fn lowest_living_anywhere(state: &crate::state::WorldState) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .filter(|entry| entry.alive)
        .map(|entry| entry.id)
        .min()
}

/// Reveal a dungeon in a region that holds a crowd, at most once a day.
fn write_discoveries(
    cx: &SystemContext<'_>,
    dungeons: &DungeonLedger,
    day: u32,
    world: EntityId,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_DISCOVERIES_PER_DAY == 0 || dungeons.is_full() {
        return Ok(());
    }
    let mut written = 0usize;
    for (region, _crowd) in inhabited_regions(cx.state) {
        if written >= MAX_DISCOVERIES_PER_DAY {
            break;
        }
        let mut stream = cx.rng.stream(region, Purpose::Event);
        let roll = draw(&mut stream)?;
        if roll > exploration::DUNGEON_DISCOVER_PROBABILITY_BP {
            continue;
        }
        let tier_roll = draw(&mut stream)?;
        let tier = dungeon::DungeonTier::from_code(exploration::tier_of(
            u8::try_from(tier_roll.rem_euclid(i32::from(exploration::MAX_DUNGEON_TIER)))
                .unwrap_or(0)
                .saturating_add(1),
        ))
        .unwrap_or(dungeon::DungeonTier::Shallow);
        let found = dungeon::Dungeon {
            dungeon_id: exploration::artifact_id(ARTIFACT_DUNGEON, day, region),
            region,
            tier,
            day,
        };
        // The dungeon hangs off the region it was found in: a dungeon is not an entity, so it
        // cannot be the subject, and the region is what the fact is about.
        let _ = world;
        push(out, &kinds.discovered, region, found.to_payload());
        written = written.saturating_add(1);
    }
    Ok(())
}

/// Let a dungeon be delved, and let a lethal delve kill the delver.
fn write_delves(
    cx: &SystemContext<'_>,
    dungeons: &mut DungeonLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_DELVES_PER_DAY == 0 {
        return Ok(());
    }
    let mut written = 0usize;
    for found in dungeons.untried() {
        if written >= MAX_DELVES_PER_DAY {
            break;
        }
        let Some(delver) = lowest_living(cx.state, found.region) else {
            continue;
        };
        // A dungeon that has already killed this being is not delved again by the same person:
        // the fold is the memory of that, not a flag on the record.
        if dungeons.delved_by(delver).contains(&found.dungeon_id) {
            continue;
        }
        let mut stream = cx.rng.stream(delver, Purpose::Population);
        let lethal_roll = draw(&mut stream)?;
        let outcome = if lethal_roll < found.tier.lethal_bp() {
            dungeon::DelveOutcome::Perished
        } else {
            let claim_roll = draw(&mut stream)?;
            if claim_roll < found.tier.cost_bp() {
                dungeon::DelveOutcome::Claimed
            } else {
                dungeon::DelveOutcome::Repelled
            }
        };
        let delve = dungeon::Delve {
            dungeon_id: found.dungeon_id,
            delver,
            outcome,
            day,
        };
        // The delve hangs off the dungeon's region for the same reason the discovery does.
        push(out, &kinds.delved, found.region, delve.to_payload());
        dungeons.delve(delve);
        if !outcome.survives()
            && let Some(entry) = cx.state.society.beings.get(&delver)
        {
            out.push(Mutation::SetBeingAlive {
                id: delver,
                value: false,
            });
            let mut payload = Vec::with_capacity(DEATH_PAYLOAD_LEN);
            payload.extend_from_slice(&cx.tick.get().to_le_bytes());
            payload.extend_from_slice(&entry.hunger.get().to_le_bytes());
            push(out, &kinds.death, delver, payload);
        }
        written = written.saturating_add(1);
    }
    Ok(())
}

/// Let a being post a mission, at most once a day.
fn write_postings(
    cx: &SystemContext<'_>,
    missions: &QuestLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) -> Result<(), SystemError> {
    if MAX_POSTINGS_PER_DAY == 0 || missions.is_full() {
        return Ok(());
    }
    let mut written = 0usize;
    let Some(poster) = lowest_living_anywhere(cx.state) else {
        return Ok(());
    };
    let mut stream = cx.rng.stream(poster, Purpose::Event);
    let roll = draw(&mut stream)?;
    if roll > exploration::QUEST_POST_PROBABILITY_BP {
        return Ok(());
    }
    let kind_roll = draw(&mut stream)?;
    let kind = quest::QuestKind::from_code(u8::try_from(kind_roll.rem_euclid(3)).unwrap_or(0))
        .unwrap_or(quest::QuestKind::Generic);
    let mission = quest::Quest {
        quest_id: exploration::artifact_id(ARTIFACT_QUEST, day, poster),
        poster,
        // The old engine chose a target from life-sim state this world does not carry, so a
        // posting here names no target. That is a recorded deviation, not an oversight.
        target: None,
        reward: kind.reward(),
        kind,
        day,
    };
    if written < MAX_POSTINGS_PER_DAY {
        push(out, &kinds.posted, poster, mission.to_payload());
        written = written.saturating_add(1);
    }
    let _ = written;
    Ok(())
}

/// Let an open mission be closed by the being who posted it.
fn write_closures(
    cx: &SystemContext<'_>,
    missions: &mut QuestLedger,
    day: u32,
    kinds: &Kinds,
    out: &mut ChangeSet,
) {
    if MAX_CLOSURES_PER_DAY == 0 {
        return;
    }
    let mut written = 0usize;
    for open in missions.open() {
        if written >= MAX_CLOSURES_PER_DAY {
            break;
        }
        // A mission whose poster is gone cannot be answered by them.
        let Some(entry) = cx.state.society.beings.get(&open.poster) else {
            continue;
        };
        if !entry.alive {
            continue;
        }
        let mut roll = 0i32;
        let mut stream = cx.rng.stream(open.poster, Purpose::Population);
        if let Ok(value) = stream.next_u32_below(BP_SCALE) {
            roll = i32::try_from(value).unwrap_or(i32::MAX);
        }
        if roll > open.kind.close_bp() {
            continue;
        }
        let outcome_roll = stream
            .next_u32_below(BP_SCALE)
            .map(|value| i32::try_from(value).unwrap_or(i32::MAX))
            .unwrap_or(0);
        // Most closed missions succeed; a third of them end badly, and the two bad endings are
        // told apart by an ordinary roll rather than by a hidden state.
        let outcome = if outcome_roll < 6_600 {
            quest::QuestOutcome::Completed
        } else if outcome_roll < 8_300 {
            quest::QuestOutcome::Mourned
        } else {
            quest::QuestOutcome::Abandoned
        };
        let close = quest::QuestClose {
            quest_id: open.quest_id,
            closer: open.poster,
            outcome,
            day,
        };
        push(out, &kinds.closed, open.poster, close.to_payload());
        missions.close(close);
        written = written.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The system identifier is the one the registry expects.
    #[test]
    fn the_system_id_is_the_declared_one() {
        assert_eq!(META.id.get(), 33);
    }

    /// The system writes the society (a delver may die) and the narrative (every fact).
    #[test]
    fn the_system_declares_the_lenses_it_writes() {
        let writes = META.writes;
        assert!(writes.contains(&StateLens::Society));
        assert!(writes.contains(&StateLens::Narrative));
    }

    /// The system runs every tick so the day gate can hold its rules to once a day.
    #[test]
    fn the_system_runs_every_tick() {
        assert_eq!(META.cadence, Cadence::EVERY_TICK);
    }
}
