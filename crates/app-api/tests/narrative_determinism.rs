//! The red line: narrative prose must not touch `state_hash` (§4.5, §5.2).
//!
//! `state_hash = blake3(postcard(WorldState))`. If a model's sentence could reach `WorldState`,
//! then two runs of the same seed would disagree the moment the model was switched on, and
//! replay would break. So this test runs **the same seed twice**: once with no narrative at all,
//! once with one sentence attached to every accepted proposal, and compares the hash after every
//! single tick.
//!
//! The two runs get identical worlds (same world id, same seed, same state) and submit the same
//! intents at the same ticks. The only difference is the prose in the side channel.

use world_domain::{
    BasisPoints, BeingActionPayload, BeingIntent, ContextHash, EntityId, EntityKind, Grams, KindId,
    PROPOSAL_KIND_BEING_ACTION, Payload, ProposalEnvelope, ProposalId, Revision, Source, Tick,
    WorldId,
};
use world_sim::state::{Being, Location, Region, WorldMeta, WorldState, default_clock};
use world_sim::{Fingerprint, WorldSession, default_registry, subject_fingerprint};
use world_store::{NarrativeStore, SqliteSaveSink, WorldPaths};

use app_api::{NarratedCandidate, submit_narrated};

const WORLD_ID_BYTE: u8 = 0x7c;
const WORLD_SEED: u64 = 99;
const START_TICK: u64 = 1_000;
const TICKS: u64 = 12;
const EXPIRY_MARGIN: u64 = 500;

fn world_id() -> WorldId {
    WorldId::from_bytes([WORLD_ID_BYTE; 16])
}

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("fixture entity ids are valid")
}

fn world_state() -> WorldState {
    let mut state = WorldState {
        meta: WorldMeta {
            world_id: world_id(),
            world_seed: WORLD_SEED,
            name: "Determinism".to_string(),
            tick: Tick::new(START_TICK),
            revision: Revision::new(1),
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
            food_capacity: Grams::new(5_000),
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
            food_stock: Grams::new(2_000),
            food_capacity: Grams::new(3_000),
            regen_per_tick: Grams::new(5),
        },
    );

    for (counter, name, hunger) in [(1_u128, "Ayla", 1_500_i32), (2, "Borin", 2_500)] {
        let id = entity(EntityKind::Being, counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: name.to_string(),
                location: camp,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::new(7_000),
                alive: true,
            },
        );
    }

    state
}

/// A data directory that removes itself.
struct Scratch {
    data_dir: std::path::PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let unique = format!(
            "app-api-narr-det-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let data_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&data_dir).expect("create the temporary data dir");
        Self { data_dir }
    }

    fn paths(&self) -> WorldPaths {
        WorldPaths::under_data_dir(&self.data_dir, &world_id().to_hex())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.data_dir);
    }
}

/// One model proposal per being per tick, matching the world as it stands at that tick.
fn envelope(
    session: &WorldSession<SqliteSaveSink>,
    being: EntityId,
    intent: BeingIntent,
    tick: Tick,
) -> ProposalEnvelope {
    let fingerprint =
        subject_fingerprint(session.world(), being).expect("the subject is in the world");
    ProposalEnvelope::new(
        // Unique per (being, tick): a repeated id would be answered from the first decision and
        // the two runs would diverge for a reason that has nothing to do with prose.
        ProposalId::new(format!("narr-det-{being}-{}", tick.get()))
            .expect("the derived ids are valid"),
        session.world_id(),
        tick,
        Tick::new(tick.get() + EXPIRY_MARGIN),
        ContextHash::from_bytes(fingerprint),
        Source::Model,
        being,
        KindId::new(PROPOSAL_KIND_BEING_ACTION).expect("the kind is valid"),
        Payload::new(BeingActionPayload::new(being, intent).to_bytes()),
    )
    .expect("the fixture envelope is valid")
}

/// Runs the seed once and returns the hash after every tick, plus how much prose was stored.
fn run(label: &str, narrated: bool) -> (Vec<String>, u64) {
    let scratch = Scratch::new(label);
    let paths = scratch.paths();
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("open the index");
    let registry = default_registry().expect("build the default registry");
    let mut session = WorldSession::new(world_state(), registry, sink);
    session.start().expect("start ticking");

    // With narrative off the side channel is never opened at all, which is also what the
    // production path does (`AiPump::narrative` defaults to false).
    let mut store = if narrated {
        Some(NarrativeStore::open(&paths.narratives()).expect("open the side channel"))
    } else {
        None
    };

    let mut hashes = Vec::new();
    let mut attached = 0_u64;
    for step in 0..TICKS {
        let tick = session.tick();
        // Both beings get an intent every tick, in id order, exactly like the pump would.
        let mut candidates = Vec::new();
        let intent = if step % 2 == 0 {
            BeingIntent::Forage
        } else {
            BeingIntent::Rest
        };
        for (counter, _name, _hunger) in [(1_u128, "Ayla", 1_500_i32), (2, "Borin", 2_500)] {
            let being = entity(EntityKind::Being, counter);
            let proposal = envelope(&session, being, intent, tick);
            candidates.push(if narrated {
                NarratedCandidate::narrated(
                    proposal,
                    format!("Tick {}: {} chooses {intent:?}.", tick.get(), being),
                )
            } else {
                NarratedCandidate::plain(proposal)
            });
        }

        let (_submission, attach) = submit_narrated(&mut session, store.as_mut(), &candidates);
        attached += u64::from(attach.attached);

        session.advance(1).expect("the tick is accepted");
        hashes.push(Fingerprint::of(session.world()).to_hex());
    }

    if let Some(store) = store.as_ref() {
        // The prose really is in the side channel, not merely counted.
        let rows = store
            .rows_for_world(world_id())
            .expect("the side channel answers");
        assert_eq!(
            rows.len(),
            usize::try_from(attached).expect("small enough"),
            "every counted sentence must be a stored row"
        );
        for row in &rows {
            assert!(row.is_intact(), "stored text must match its hash: {row:?}");
        }
    } else {
        assert!(
            !paths.narratives().exists(),
            "the non-narrative run must not create the side channel"
        );
    }

    (hashes, attached)
}

#[test]
fn the_same_seed_produces_the_same_state_hash_list_with_and_without_prose() {
    let (without, attached_without) = run("off", false);
    let (with, attached_with) = run("on", true);

    assert_eq!(
        without.len(),
        usize::try_from(TICKS).expect("small"),
        "one hash per tick"
    );
    assert_eq!(attached_without, 0, "the plain run stores nothing");
    assert_eq!(
        attached_with,
        TICKS * 2,
        "the narrated run stores one sentence per being per tick"
    );

    // Printed so the evidence is a pair of hash lists a reviewer can compare by eye, not only a
    // green assertion. `cargo test ... -- --nocapture` shows it.
    eprintln!("--- determinism: same seed, narrative off vs on ---");
    eprintln!("world_id=0x7c world_seed=99 start_tick={START_TICK} ticks={TICKS}");
    for (index, (off, on)) in without.iter().zip(with.iter()).enumerate() {
        let tick = START_TICK + 1 + index as u64;
        eprintln!("tick {tick:>6}  off={off}  on={on}  equal={}", off == on);
    }

    // Per-tick comparison, so a divergence is reported with the tick it starts at rather than
    // as two opaque lists.
    for (index, (left, right)) in without.iter().zip(with.iter()).enumerate() {
        assert_eq!(
            left,
            right,
            "state_hash diverged at tick {} (0-based step {index}): narrative mode must not \
             change the world",
            START_TICK + 1 + index as u64
        );
    }
    assert_eq!(without, with, "the whole lists must be equal");
}

#[test]
fn the_hash_list_is_stable_across_repeated_runs() {
    // Guards the test above: if the run itself were not deterministic, comparing two runs would
    // prove nothing.
    let (first, _) = run("stable-a", false);
    let (second, _) = run("stable-b", false);
    assert_eq!(first, second, "the seed must replay identically");
    assert!(
        first.windows(2).all(|pair| pair[0] != pair[1]),
        "the world must actually change between ticks, or the comparison is vacuous: {first:?}"
    );
}

/// The counter-proof for the red line: if a sentence *did* reach `WorldState`, the hash would move.
///
/// This is the check that makes the equality test above meaningful rather than vacuous. It cannot
/// be done by wiring prose into the real state — `WorldSession` exposes `world()` and never a
/// mutable `world_mut()`, and `crates/world-sim` is outside this slice's write scope — so the
/// sentence is injected into a **clone** of the state and the hash of the clone is compared with
/// the hash of the real one. Same hash function, same payload, only the prose differs.
#[test]
fn a_sentence_inside_the_state_would_move_the_hash() {
    let (hashes, _) = run("sensitivity", false);
    let mut session = plain_session("sensitivity-hash");
    let before = Fingerprint::of(session.world());
    let text = "I am simply waiting for the hunger to drop.";

    // A clone plus the sentence is exactly what "prose inside WorldState" would look like to
    // `state_hash`, minus the code change that would be needed to get it there.
    let mut polluted = session.world().clone();
    polluted.meta.name.push_str(text);
    let after = Fingerprint::of(&polluted);

    assert_ne!(
        before.to_hex(),
        after.to_hex(),
        "the hash must cover the field the prose landed in, or the red line would be untested"
    );
    eprintln!("--- red-line sensitivity ---");
    eprintln!("clean   state_hash={}", before.to_hex());
    eprintln!("polluted state_hash={}", after.to_hex());
    eprintln!(
        "same state object, only meta.name differs by {} bytes",
        text.len()
    );

    // The world itself is untouched: the real session still hashes to the clean value, and the
    // narrated run's list is unchanged.
    assert_eq!(session.world().meta.name, "Determinism");
    let (again, _) = run("sensitivity-again", false);
    assert_eq!(
        hashes, again,
        "the sensitivity check must not perturb the run"
    );
    let _ = &mut session;
}

/// A session with no proposals at all, for state-hash comparison.
fn plain_session(label: &str) -> WorldSession<SqliteSaveSink> {
    let dir = std::env::temp_dir().join(format!(
        "app-api-narr-sensitivity-{}-{label}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let paths = WorldPaths::under_data_dir(&dir, &world_id().to_hex());
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("sink opens");
    let mut session = WorldSession::new(
        world_state(),
        default_registry().expect("build the default registry"),
        sink,
    );
    session.start().expect("the session starts");
    session
}
