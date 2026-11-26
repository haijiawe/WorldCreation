//! Retention: what the log drops, what it must never drop, and what that is worth (JOB-0048).
//!
//! [`world_sim::retention`] is a pure policy module. Its unit tests pin the kind table. This file
//! pins the four claims that make a retention policy worth having rather than a data-loss bug:
//!
//! * **a durable fact survives any budget** — `keep = 0` still keeps every war, dynasty, disaster
//!   and anchor, because those have no other home in the state;
//! * **the budget bounds the derived kinds and nothing else** — the newest `keep` contacts and
//!   tick digests stay, the rest go;
//! * **order is preserved and the sequence numbers are untouched** — pruning is a filter, not a
//!   renumbering, so every surviving event keeps the `EventSequence` it was committed with;
//! * **it is worth doing** — a real world driven by the shipped registry loses most of its log to
//!   this policy without losing a single durable fact.

mod common;

use std::collections::BTreeSet;

use world_domain::{EventActor, EventEnvelope, EventId, KindId, Payload, Tick};

use world_sim::retention::{DERIVED_KEEP, Retention, derived_kinds, plan, prune, retention_of};
use world_sim::state::WorldState;

/// Every event in the log, oldest first, as `(kind, sequence)` pairs.
fn shape(state: &WorldState) -> Vec<(String, u32)> {
    state
        .narrative
        .events
        .iter()
        .map(|event| (event.kind().as_str().to_string(), event.sequence().get()))
        .collect()
}

/// Append one fact to the log as if a system had written it, advancing the sequence.
fn plant(state: &mut WorldState, kind: &str) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        EventId::new(format!("planted_{}", sequence.get())).expect("event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        KindId::new(kind).expect("kind"),
        EventActor::System(world_domain::SystemId::new(37)),
        world_sim::state::WorldState::default()
            .physical
            .primary_planet
            .unwrap_or_else(|| primary(state)),
        Payload::new(Vec::new()),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("sequence room");
}

/// A subject that exists in `state`, for the planted events.
fn primary(state: &WorldState) -> world_domain::EntityId {
    state
        .physical
        .primary_planet
        .or_else(|| state.physical.regions.keys().next().copied())
        .or_else(|| state.physical.locations.keys().next().copied())
        .expect("the arm builds at least one entity")
}

/// A world with one region and one location, so planted facts have a legal subject.
fn seeded() -> WorldState {
    use world_domain::{EntityKind, Grams};
    let mut state = WorldState::default();
    state.meta.world_seed = 48;
    let region = world_domain::EntityId::from_parts(EntityKind::Region, 1).expect("region");
    let location = world_domain::EntityId::from_parts(EntityKind::Location, 1).expect("location");
    state.physical.regions.insert(
        region,
        world_sim::state::Region {
            id: region,
            name: "r".to_string(),
            climate_code: 8,
            food_capacity: Grams::new(1_000),
            x: 0,
            y: 0,
        },
    );
    state.physical.locations.insert(
        location,
        world_sim::state::Location {
            id: location,
            region,
            name: "l".to_string(),
            food_stock: Grams::new(500),
            food_capacity: Grams::new(1_000),
            regen_per_tick: Grams::ZERO,
        },
    );
    state
}

/// A log with `contacts` contacts interleaved with one durable fact every ten events.
fn interleaved(contacts: usize, durable_every: usize) -> WorldState {
    let mut state = seeded();
    for index in 0..contacts {
        plant(&mut state, "being.contact");
        plant(&mut state, "narrative.tick_digest");
        if durable_every > 0 && index % durable_every == 0 {
            plant(&mut state, "politics.dynasty_ascended");
            plant(&mut state, "military.war");
            plant(&mut state, "fate.anchor_due");
        }
    }
    state
}

#[test]
fn a_durable_fact_survives_any_budget() {
    // The property the module exists to guarantee. `keep = 0` is the adversarial input: it asks
    // the policy to drop everything it is allowed to drop.
    let mut state = interleaved(50, 5);
    let durable_before: Vec<(String, u32)> = shape(&state)
        .into_iter()
        .filter(|(kind, _)| retention_of(kind) == Retention::Durable)
        .collect();
    assert!(
        !durable_before.is_empty(),
        "the arm must plant durable facts or it proves nothing"
    );

    let executed = prune(&mut state, 0);
    assert!(executed.drop > 0, "a budget of zero must drop something");

    let durable_after: Vec<(String, u32)> = shape(&state)
        .into_iter()
        .filter(|(kind, _)| retention_of(kind) == Retention::Durable)
        .collect();
    assert_eq!(
        durable_after, durable_before,
        "a durable fact was dropped, or its sequence was changed"
    );
    // And every derived event is gone, because the budget was zero.
    let derived_left = state
        .narrative
        .events
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
        .count();
    assert_eq!(derived_left, 0);
}

#[test]
fn the_budget_keeps_the_newest_of_each_derived_kind() {
    let mut state = interleaved(40, 8);
    let all = shape(&state);
    let contacts_before: Vec<u32> = all
        .iter()
        .filter(|(kind, _)| kind == "being.contact")
        .map(|(_, sequence)| *sequence)
        .collect();
    let digests_before: Vec<u32> = all
        .iter()
        .filter(|(kind, _)| kind == "narrative.tick_digest")
        .map(|(_, sequence)| *sequence)
        .collect();
    assert_eq!(contacts_before.len(), 40);
    assert_eq!(digests_before.len(), 40);

    let executed = prune(&mut state, 10);
    assert_eq!(
        executed.drop, 60,
        "forty contacts and forty digests, ten each kept"
    );

    let after = shape(&state);
    let contacts_after: Vec<u32> = after
        .iter()
        .filter(|(kind, _)| kind == "being.contact")
        .map(|(_, sequence)| *sequence)
        .collect();
    let digests_after: Vec<u32> = after
        .iter()
        .filter(|(kind, _)| kind == "narrative.tick_digest")
        .map(|(_, sequence)| *sequence)
        .collect();
    // The newest ten of each, in the order they were committed.
    assert_eq!(contacts_after, contacts_before[30..].to_vec());
    assert_eq!(digests_after, digests_before[30..].to_vec());
}

#[test]
fn pruning_filters_and_never_renumbers() {
    let mut state = interleaved(30, 6);
    let before: Vec<u32> = state
        .narrative
        .events
        .iter()
        .map(|event| event.sequence().get())
        .collect();
    let next_before = state.narrative.next_sequence;
    prune(&mut state, 4);
    let after: Vec<u32> = state
        .narrative
        .events
        .iter()
        .map(|event| event.sequence().get())
        .collect();

    // Surviving sequences are a subsequence of the originals: order preserved, nothing invented.
    let mut cursor = 0usize;
    for sequence in &after {
        while cursor < before.len() && before[cursor] != *sequence {
            cursor += 1;
        }
        assert!(
            cursor < before.len(),
            "sequence {sequence} was invented by pruning"
        );
        cursor += 1;
    }
    assert!(
        after.len() < before.len(),
        "the arm must actually drop something"
    );
    // The next sequence number is untouched: pruning removes history, it does not roll time back.
    assert_eq!(state.narrative.next_sequence, next_before);
    // And the survivors are strictly increasing, which is the log's own invariant.
    for pair in after.windows(2) {
        assert!(pair[0] < pair[1]);
    }
}

#[test]
fn a_log_under_budget_is_untouched() {
    let mut state = interleaved(5, 0);
    let before = shape(&state);
    let executed = prune(&mut state, DERIVED_KEEP);
    assert!(executed.is_noop());
    assert_eq!(shape(&state), before);
    // And the plan agrees with the execution.
    let computed = plan(&state.narrative.events, DERIVED_KEEP);
    assert_eq!(computed.drop, 0);
    assert_eq!(computed.keep(), state.narrative.events.len());
}

#[test]
fn a_real_world_loses_most_of_its_log_and_no_history() {
    // The measurement that justifies the policy: drive the shipped registry for a few hundred
    // ticks and see what a single prune costs.
    use world_sim::{SystemRegistry, advance_once};

    let mut state = seeded();
    // A crowd, so contacts actually fire.
    for counter in 1..=40u128 {
        let id = world_domain::EntityId::from_parts(world_domain::EntityKind::Being, counter)
            .expect("being");
        state.society.beings.insert(
            id,
            world_sim::state::Being {
                id,
                name: format!("b{counter}"),
                location: world_sim::state::WorldState::default()
                    .physical
                    .locations
                    .keys()
                    .next()
                    .copied()
                    .unwrap_or_else(|| primary(&state)),
                hunger: world_domain::BasisPoints::new(1_000),
                energy: world_domain::BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    // Point the crowd at the arm's own location.
    let home = primary(&state);
    for being in state.society.beings.values_mut() {
        being.location = home;
    }

    let registry: SystemRegistry = world_sim::systems::default_registry().expect("registry");
    for _ in 0..200 {
        advance_once(&mut state, &registry).expect("the tick runs");
    }
    let before_total = state.narrative.events.len();
    let durable_before: BTreeSet<u32> = state
        .narrative
        .events
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Durable)
        .map(|event| event.sequence().get())
        .collect();
    assert!(
        before_total > DERIVED_KEEP,
        "the arm must exceed the budget"
    );

    // Two hundred ticks with forty beings produce fewer contact events than a four-hundred-tick
    // arm would, so the budget has to be set at what the arm actually produces — not at
    // `DERIVED_KEEP`, which is sized for a world of thousands of beings. The property under test
    // is "durable facts survive", and it only means something when the prune really removes
    // something, so the budget here is one eighth of the derived volume.
    let derived_before = state
        .narrative
        .events
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
        .count();
    assert!(
        derived_before > 8,
        "the arm needs enough derived events to prune: {derived_before}"
    );
    let budget = derived_before / 8;

    let executed = prune(&mut state, budget);
    assert!(
        executed.drop > 0,
        "the arm pruned nothing at budget {budget}"
    );
    let durable_after: BTreeSet<u32> = state
        .narrative
        .events
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Durable)
        .map(|event| event.sequence().get())
        .collect();
    assert_eq!(
        durable_after, durable_before,
        "pruning a driven world lost history"
    );
    // Most of what went was derived, and the log is now bounded by the budget per derived kind.
    let derived_after = state
        .narrative
        .events
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
        .count();
    // 上界是「预算 × 派生种类数」而不是「预算 × 2」：这个测试数的是**全部**派生事件，
    // 而 `prune` 的预算是**每一类**各一份。R7a 之前恰好只有两类（being.contact 与
    // narrative.tick_digest），所以写成 2 与写成种类数当时是同一个数；现在 seir.census
    // 是第三类，写死的 2 会把一条正确的行为判成失败。改成 `derived_kinds().len()` 是让
    // 断言继续表达它本来就在表达的那条不变量，而不是放宽它。
    assert!(
        derived_after <= budget * derived_kinds().len(),
        "derived events are not bounded: {derived_after} left at budget {budget} x {} kind(s)",
        derived_kinds().len()
    );
    assert!(executed.drop > 0);
}

#[test]
fn a_second_prune_is_a_noop() {
    // Idempotence: a caller that prunes every tick must not pay for it after the first time.
    let mut state = interleaved(60, 10);
    let first = prune(&mut state, 5);
    assert!(first.drop > 0);
    let snapshot = shape(&state);
    let second = prune(&mut state, 5);
    assert!(second.is_noop(), "pruning twice dropped more: {second:?}");
    assert_eq!(shape(&state), snapshot);
}

#[test]
fn the_plan_predicts_what_prune_does_not_just_how_much() {
    // `plan` is a dry run, so its `drop` count must equal what `prune` then removes — and the
    // prediction must be the *newest* events, not merely the right number of them. Counting
    // forward instead of backward gives the same total while keeping the oldest, which is why the
    // count alone is not the assertion.
    let mut state = interleaved(40, 8);
    let before = shape(&state);
    let predicted = plan(&state.narrative.events, 6);
    assert!(predicted.drop > 0);

    let executed = prune(&mut state, 6);
    assert_eq!(
        executed, predicted,
        "the dry run and the execution disagree"
    );
    assert_eq!(state.narrative.events.len(), predicted.keep());

    // The survivors are exactly the tail of each derived kind plus every durable event, in order.
    let mut kept_contacts = 0usize;
    let mut kept_digests = 0usize;
    let mut tail: Vec<(String, u32)> = Vec::new();
    for (kind, sequence) in before.iter().rev() {
        if retention_of(kind) != Retention::Derived {
            continue;
        }
        let counter = if kind == "being.contact" {
            &mut kept_contacts
        } else {
            &mut kept_digests
        };
        *counter += 1;
        if *counter <= 6 {
            tail.push((kind.clone(), *sequence));
        }
    }
    let tail: Vec<(String, u32)> = tail.into_iter().rev().collect();
    let derived_after: Vec<(String, u32)> = shape(&state)
        .into_iter()
        .filter(|(kind, _)| retention_of(kind) == Retention::Derived)
        .collect();
    assert_eq!(
        derived_after, tail,
        "the surviving derived events are not the newest ones"
    );
}

#[test]
fn the_session_prunes_and_a_driven_session_stays_bounded() {
    // The wiring arm: `prune` being correct is worthless if nothing calls it. This drives a real
    // `WorldSession` far enough that its log would exceed the budget and checks it does not.
    //
    // It uses the shared fixture in `tests/common/` rather than a hand-built world: that world is
    // known to tick, which matters here — an arm that runs zero ticks would satisfy every
    // "bounded" assertion below while proving nothing. The arm therefore asserts, first, that it
    // really did advance.
    use crate::common::in_memory_sink::InMemorySink;
    use crate::common::sample_state;
    use world_sim::session::WorldSession;

    let mut session = WorldSession::new(
        sample_state(48),
        world_sim::systems::default_registry().expect("the shipped registry"),
        InMemorySink::new(),
    );
    // A session starts in `Ready` and refuses to advance until it is started; the proposals
    // fixture does the same.
    session.start().expect("a fresh session starts");
    // More ticks than the budget can hold, so an unpruned log is impossible to miss.
    let ticks = u64::try_from(DERIVED_KEEP).unwrap_or(1) * 2;
    let mut advanced = 0u64;
    for _ in 0..ticks {
        if session.advance(1).is_err() {
            break;
        }
        advanced += 1;
    }
    assert!(
        advanced > 0,
        "the arm advanced no ticks at all, so it proves nothing about pruning"
    );
    let log = &session.world().narrative.events;
    let derived = log
        .iter()
        .filter(|event| retention_of(event.kind().as_str()) == Retention::Derived)
        .count();
    // 同一条不变量：预算按种类各算一份，所以上界是 `DERIVED_KEEP × 派生种类数`。
    assert!(
        derived <= DERIVED_KEEP * derived_kinds().len(),
        "the session's log is not bounded: {derived} derived events after {advanced} ticks \
         at a per-kind budget of {DERIVED_KEEP} over {} kind(s)",
        derived_kinds().len()
    );
    // The crisp discriminator: `narrative_system` files exactly one `narrative.tick_digest` per
    // tick, so an unpruned session log holds *exactly* `advanced` of them. Anything fewer means
    // the retention pass ran. Comparing the whole log length instead would prove nothing — most
    // of it is durable history that must stay.
    let digests = log
        .iter()
        .filter(|event| event.kind().as_str() == "narrative.tick_digest")
        .count();
    let ticks = usize::try_from(advanced).unwrap_or(usize::MAX);
    assert!(
        digests < ticks,
        "the session filed one digest per tick and kept all {digests} of them for {ticks} ticks, \
         so it never pruned"
    );
    assert!(
        digests <= DERIVED_KEEP,
        "the digest kind is not bounded: {digests} kept at a budget of {DERIVED_KEEP}"
    );
}

#[test]
fn the_default_kind_survives_a_world_that_never_classified_it() {
    // The negative arm: a kind nobody has ever heard of must behave like a durable one. If the
    // table's default ever flips, this is the arm that fails.
    let mut state = seeded();
    let subject = primary(&state);
    for kind in [
        "some.future.kind",
        "being.contact_attempt",
        "politics.unknown",
    ] {
        plant(&mut state, kind);
    }
    assert_eq!(state.narrative.events.len(), 3);
    let executed = prune(&mut state, 0);
    assert!(
        executed.is_noop(),
        "an unclassified kind was treated as droppable"
    );
    assert_eq!(state.narrative.events.len(), 3);
    for event in &state.narrative.events {
        assert_eq!(event.subject(), subject);
    }
    assert_eq!(Tick::ZERO, state.meta.tick);
}

// ------------------------------------------------------------- the archive (OPEN-25)

/// The session archiving arm: a world whose durable log exceeds `DURABLE_KEEP` must move its
/// oldest durable facts into the archive before the snapshot is written.
///
/// This is the reconciliation criterion measured rather than asserted: the number of records the
/// sink received equals the number of durable events that left the live log, and the digest the
/// state ends up claiming is the digest those records produce.
#[test]
fn the_session_archives_the_oldest_durable_events_before_saving() {
    use crate::common::in_memory_sink::InMemorySink;
    use world_sim::retention::{DURABLE_KEEP, commit_archive, plan_archive};
    use world_sim::session::WorldSession;

    let mut state = seeded();
    let planted = DURABLE_KEEP + 500;
    for _ in 0..planted {
        plant(&mut state, "being.durable_fact");
    }
    let before = state.narrative.events.len();
    assert_eq!(before, planted);

    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session =
        WorldSession::new(state, world_sim::systems::default_registry().unwrap(), sink);
    session.start().expect("a fresh session starts");
    session
        .save()
        .expect("the archive is written and the save succeeds");

    let world = session.world();
    assert_eq!(
        world.narrative.events.len(),
        DURABLE_KEEP,
        "the live log should hold exactly the durable budget"
    );
    assert_ne!(
        world.narrative.archive_digest, [0u8; 32],
        "the world claims no archive but events left the log"
    );
    let archived = handle.archived();
    assert_eq!(
        archived.len(),
        before - DURABLE_KEEP,
        "the archive holds a different number of records than the log lost"
    );
    assert_eq!(
        world.narrative.archive_digest,
        handle.archive_digest(),
        "the state claims a digest the sink's archive does not carry"
    );
    assert_eq!(
        world.narrative.archived_through.get(),
        archived.last().unwrap().sequence,
        "the watermark is not the last archived sequence"
    );

    // The claim is verifiable from the records alone, which is what replay will do.
    let mut digest = world_store::archive::EMPTY_DIGEST;
    for record in &archived {
        digest = world_store::archive::chain_step(&digest, &record.encode());
    }
    assert_eq!(digest, world.narrative.archive_digest);

    // A second save with nothing to archive must not move the boundary.
    let after_first = world.narrative.archive_digest;
    session.save().expect("a second save succeeds");
    assert_eq!(session.world().narrative.archive_digest, after_first);
    assert_eq!(handle.archived().len(), archived.len());

    // And the plan/commit pair is still a pure function: planning the archived world again
    // returns nothing, because nothing is above the cap.
    assert!(plan_archive(session.world(), DURABLE_KEEP, DERIVED_KEEP).is_none());
    let _ = commit_archive;
}

/// The failure arm: if the archive cannot be written, the save aborts with `SinkStep::Archive`
/// and the world is left exactly as it was — no digest claimed, no events lost.
#[test]
fn a_failed_archive_write_leaves_the_world_untouched() {
    use crate::common::in_memory_sink::InMemorySink;
    use world_sim::SessionError;
    use world_sim::SinkStep;
    use world_sim::retention::DURABLE_KEEP;
    use world_sim::session::WorldSession;

    let mut state = seeded();
    for _ in 0..(DURABLE_KEEP + 200) {
        plant(&mut state, "being.durable_fact");
    }
    let before = state.clone();
    let log_before = before.narrative.events.len();

    let sink = InMemorySink::new();
    let handle = sink.handle();
    handle.fail_archive(true);
    let mut session =
        WorldSession::new(state, world_sim::systems::default_registry().unwrap(), sink);
    session.start().expect("a fresh session starts");

    let error = session.save().expect_err("the save must fail");
    match error {
        SessionError::Save {
            step: SinkStep::Archive,
            ..
        } => {}
        other => panic!("expected an archive failure, got {other}"),
    }
    let world = session.world();
    assert_eq!(
        world.narrative.events.len(),
        log_before,
        "the live log lost events even though the archive write failed"
    );
    assert_eq!(
        world.narrative.archive_digest, [0u8; 32],
        "the world claims an archive the file does not contain"
    );
    assert!(handle.archived().is_empty(), "records were archived anyway");
    assert_eq!(
        handle.counts().commits,
        0,
        "a snapshot was committed despite the archive failure"
    );
}

/// The replay arm: a world whose archive lost one record must not load.
///
/// This is the "never degrade to skip the check" half of OPEN-25. The live log is intact and the
/// snapshot still decodes; the only thing wrong is that the removed prefix is shorter than the
/// state claims, and that alone has to stop replay — otherwise a silently truncated archive would
/// look exactly like an archive that had never held the record.
#[test]
fn a_lost_archived_record_stops_replay() {
    use crate::common::in_memory_sink::InMemorySink;
    use world_sim::SessionError;
    use world_sim::SinkStep;
    use world_sim::retention::DURABLE_KEEP;
    use world_sim::session::WorldSession;

    let mut state = seeded();
    for _ in 0..(DURABLE_KEEP + 300) {
        plant(&mut state, "being.durable_fact");
    }
    let world_id = state.meta.world_id;

    let sink = InMemorySink::new();
    let handle = sink.handle();
    let mut session = WorldSession::new(
        state,
        world_sim::systems::default_registry().unwrap(),
        sink.clone(),
    );
    session.start().expect("a fresh session starts");
    session.save().expect("the save archives the prefix");
    let archived = handle.archived();
    assert!(
        archived.len() > 1,
        "the test needs at least two archived records to drop one"
    );

    // One archived record disappears, as a truncated or partially copied file would.
    handle.drop_archived(archived[0].sequence);
    let error = WorldSession::open(
        world_id,
        world_sim::systems::default_registry().unwrap(),
        sink.clone(),
    )
    .expect_err("a world whose archive lost a record must not load");
    match error {
        SessionError::Save {
            step: SinkStep::ReadArchive,
            source,
        } => {
            let text = source.to_string();
            assert!(
                text.contains("does not match"),
                "the failure should be an archive mismatch, got: {text}"
            );
        }
        other => panic!("expected an archive mismatch, got {other}"),
    }

    // And with the whole archive gone the message names the missing file, not a mismatch: a world
    // that claims an archive must never load as if it had none.
    handle.clear_archive();
    let error = WorldSession::open(
        world_id,
        world_sim::systems::default_registry().unwrap(),
        sink,
    )
    .expect_err("a world claiming an absent archive must not load");
    match error {
        SessionError::Save {
            step: SinkStep::ReadArchive,
            source,
        } => {
            let text = source.to_string();
            assert!(
                text.contains("claims an archive that is not on disk"),
                "the missing-file failure lost its message: {text}"
            );
        }
        other => panic!("expected an archive-not-on-disk failure, got {other}"),
    }
}

/// The replay arm's reconstruction: the archived state a save persisted is reproducible from the
/// unarchived log alone.
///
/// `worldctl replay` re-simulates from the oldest save, so it reaches the tick of a later save
/// with the durable prefix still in the live log, while the recorded snapshot had already moved
/// that prefix into the file. [`WorldSession::settle_archive`] replays the transaction in memory;
/// this test pins that the reconstruction is exact  same live log, same watermark, same digest,
/// same state hash  because anything less would make an honest replay look like a divergence.
#[test]
fn settle_archive_reconstructs_the_state_a_save_persisted() {
    use crate::common::in_memory_sink::InMemorySink;
    use world_sim::projection::state_hash;
    use world_sim::retention::DURABLE_KEEP;
    use world_sim::session::WorldSession;

    let mut state = seeded();
    for _ in 0..(DURABLE_KEEP + 400) {
        plant(&mut state, "being.durable_fact");
        // Interleaved derived events must not change the reconstructed boundary.
        plant(&mut state, "being.contact");
    }
    let pristine = state.clone();

    let sink = InMemorySink::new();
    let mut saved = WorldSession::new(
        state,
        world_sim::systems::default_registry().unwrap(),
        sink.clone(),
    );
    saved.start().expect("a fresh session starts");
    saved.save().expect("the save archives the prefix");
    let archived_state = saved.world();
    assert_ne!(
        archived_state.narrative.archive_digest, [0u8; 32],
        "the save was supposed to archive"
    );

    // What a replay does: start from the pre-archive log and reconstruct the transaction.
    let mut replayed = WorldSession::new(
        pristine,
        world_sim::systems::default_registry().unwrap(),
        sink,
    );
    let moved = replayed.settle_archive();
    assert!(
        moved > 0,
        "the reconstruction archived nothing, so it could not reproduce the saved state"
    );

    let reconstructed = replayed.world();
    assert_eq!(
        reconstructed.narrative.archive_digest, archived_state.narrative.archive_digest,
        "the reconstructed chain digest differs from the one the save wrote"
    );
    assert_eq!(
        reconstructed.narrative.archived_through, archived_state.narrative.archived_through,
        "the reconstructed watermark differs from the recorded one"
    );
    assert_eq!(
        state_hash(reconstructed),
        state_hash(archived_state),
        "the reconstructed world is not the world that was persisted"
    );
}
