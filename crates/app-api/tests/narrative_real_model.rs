//! Optional end-to-end test: a real `llama-server` writes a real sentence into the side channel.
//!
//! It is gated on the same three environment variables as `model-client`'s real-model test,
//! because the rest of this crate's tests must stay hermetic:
//!
//! * `WORLDCREATION_LLAMA_SERVER` — path to `llama-server.exe`.
//! * `WORLDCREATION_MODEL_GGUF` — path to the `.gguf` weights.
//! * `WORLDCREATION_LLAMA_BASE_URL` — the base URL the already-started server prints.
//!
//! This test never spawns the server: supervising a child process belongs to the sidecar crate.
//!
//! Run it with:
//!
//! ```text
//! WORLDCREATION_LLAMA_SERVER="…/llama-server.exe" \
//! WORLDCREATION_MODEL_GGUF="…/model.gguf" \
//! WORLDCREATION_LLAMA_BASE_URL="http://127.0.0.1:18080" \
//! cargo test -p app-api --test narrative_real_model -- --ignored --nocapture
//! ```
//!
//! It drives the **production** functions in the same order the pump drives them
//! (`narrative_request` → the real port → `parse_narrative_reply` → `proposal_from_response` →
//! `submit_narrated` → the side channel), so what it proves is the real wiring, not a parallel
//! copy of it. What it does *not* do is go through `Workspace::pump_ai`, because the raw reply
//! has to be printable and the pump deliberately keeps it inside the AI thread.

use std::time::Duration;

use model_client::llama::LlamaServerPort;
use model_client::{CancelToken, ModelPort};
use world_domain::{
    BasisPoints, BeingActionPayload, ContextHash, EntityId, EntityKind, Grams, KindId,
    PROPOSAL_KIND_BEING_ACTION, Payload, ProposalEnvelope, ProposalId, Revision, Source, Tick,
    WorldId,
};
use world_sim::state::{Being, Location, Region, WorldMeta, WorldState, default_clock};
use world_sim::{WorldSession, default_registry, subject_fingerprint};
use world_store::{NarrativeStore, SqliteSaveSink, WorldPaths};

use app_api::AiContext;
use app_api::{NarratedCandidate, submit_narrated};
use world_ai::narrative::{narrative_request, parse_narrative_reply};
use world_ai::proposal::proposal_from_response;

const WORLD_ID_BYTE: u8 = 0xa7;
const WORLD_TICK: u64 = 4_200;
const TIMEOUT_MS: u64 = 120_000;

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
            world_seed: 7,
            name: "Realmachine".to_string(),
            tick: Tick::new(WORLD_TICK),
            revision: Revision::new(4),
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
            food_capacity: Grams::new(2_000),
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
            food_stock: Grams::new(400),
            food_capacity: Grams::new(800),
            regen_per_tick: Grams::new(5),
        },
    );
    let id = entity(EntityKind::Being, 1);
    state.society.beings.insert(
        id,
        Being {
            id,
            name: "Ayla".to_string(),
            location: camp,
            hunger: BasisPoints::new(2_600),
            energy: BasisPoints::new(6_500),
            alive: true,
        },
    );
    state
}

/// A trimmed, non-empty environment variable.
fn env(name: &str) -> Option<String> {
    let value = std::env::var(name).ok()?;
    let trimmed = value.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

const REQUIRED_ENV: [&str; 3] = [
    "WORLDCREATION_LLAMA_SERVER",
    "WORLDCREATION_MODEL_GGUF",
    "WORLDCREATION_LLAMA_BASE_URL",
];

/// A data directory that removes itself.
struct Scratch {
    data_dir: std::path::PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let unique = format!("app-api-narr-real-{label}-{}", std::process::id());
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

/// The relay: a real model answer becomes a proposal, and only then a stored sentence.
///
/// `#[ignore]` rather than an early `return`: a normal `cargo test` run does not count it at all,
/// and running it explicitly without its three variables exits `3` instead of reporting a pass.
/// Contract §4.8 forbids the older "print SKIPPED and return" shape, because it turns "nothing
/// was verified" into a green tick.
#[test]
#[ignore = "requires a real llama-server and model: set WORLDCREATION_LLAMA_SERVER, WORLDCREATION_MODEL_GGUF and WORLDCREATION_LLAMA_BASE_URL, then run with --ignored"]
fn a_real_model_sentence_lands_in_the_side_channel() {
    let mut missing = Vec::new();
    for name in REQUIRED_ENV {
        if env(name).is_none() {
            missing.push(name);
        }
    }
    if !missing.is_empty() {
        eprintln!(
            "ERROR: this test was run explicitly but {} {} not set; it cannot prove anything, \
             so it fails instead of passing silently",
            missing.join(", "),
            if missing.len() == 1 { "is" } else { "are" }
        );
        std::process::exit(3);
    }
    let server_path = env("WORLDCREATION_LLAMA_SERVER").expect("checked above");
    let gguf_path = env("WORLDCREATION_MODEL_GGUF").expect("checked above");
    let base_url = env("WORLDCREATION_LLAMA_BASE_URL").expect("checked above");
    eprintln!(
        "RUNNING real-model narrative test against {base_url} (llama-server={server_path}, \
         gguf={gguf_path})"
    );

    // 1. A real world, on disk, so the side channel is a real file beside a real save index.
    let scratch = Scratch::new("relay");
    let paths = scratch.paths();
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("open the index");
    let registry = default_registry().expect("build the default registry");
    let mut session = WorldSession::new(world_state(), registry, sink);
    session.start().expect("start ticking");

    // 2. The context the tick path would build for this subject.
    let tick = session.tick();
    let contexts = AiContext::for_world(session.world(), tick, 1);
    assert_eq!(
        contexts.len(),
        1,
        "the fixture has exactly one live subject"
    );
    let context = &contexts[0];
    let view = context.view();

    // 3. The request the pump would build in narrative mode (empty model id = the server default).
    let request = narrative_request(view, "narr-real-1", "", TIMEOUT_MS, 0);
    eprintln!(
        "request: request_id={} max_tokens={} schema={:?}",
        request.request_id,
        request.sampling.max_tokens,
        request.json_schema.as_ref().map(|spec| spec.name.as_str()),
    );
    for message in &request.messages {
        eprintln!("  {:?}: {}", message.role, message.content);
    }

    // 4. One real round trip.
    let port = LlamaServerPort::new(base_url.clone(), String::new());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build a tokio runtime for the one call");
    let health = runtime.block_on(port.health());
    assert!(
        health.ready,
        "the real server at {base_url} is not ready: {}",
        health.detail
    );
    let response = runtime
        .block_on(port.complete(request, CancelToken::new()))
        .expect("the real server must answer the narrative request");

    eprintln!("--- raw reply from the real model ---");
    eprintln!("{}", response.text);
    eprintln!(
        "--- finish={:?} prompt_tokens={} completion_tokens={} total_ms={} request_id={} ---",
        response.finish,
        response.usage.prompt_tokens,
        response.usage.completion_tokens,
        response.latency.total_ms,
        response.request_id
    );
    assert!(
        response.usage.prompt_tokens > 0 && response.usage.completion_tokens > 0,
        "a real server reports usage: {:?}",
        response.usage
    );

    // 5. Validation: the reply must be the agreed shape before anything reaches the world.
    let reply = parse_narrative_reply(&response.text).unwrap_or_else(|error| {
        panic!(
            "the real reply failed validation ({}): {}",
            error.code(),
            response.text
        )
    });
    eprintln!(
        "validated: intent={:?} text_bytes={}",
        reply.intent,
        reply.text_bytes()
    );

    // 6. The proposal: the same constructor the pump uses, so the envelope is byte-identical to
    //    the one production would build.
    let proposal = proposal_from_response(view, &response, reply.intent, tick)
        .expect("the validated reply must become a proposal");
    eprintln!(
        "proposal: id={} subject={} kind={} base_tick={} expires_at={} payload_len={}",
        proposal.proposal_id(),
        proposal.subject_id(),
        proposal.kind(),
        proposal.base_tick().get(),
        proposal.expires_at_tick().get(),
        proposal.payload().len()
    );

    // 7. The relay into the world, and then — only if the world accepts — the sentence.
    let mut store = NarrativeStore::open(&paths.narratives()).expect("open the side channel");
    let (submission, attach) = submit_narrated(
        &mut session,
        Some(&mut store),
        &[NarratedCandidate::narrated(proposal, reply.text.clone())],
    );
    eprintln!(
        "submission: submitted={} accepted={} rejected={} expired={}",
        submission.submitted, submission.accepted, submission.rejected, submission.expired
    );
    eprintln!(
        "attach: attached={} refused={} last_code={:?}",
        attach.attached, attach.refused, attach.last_code
    );
    assert_eq!(
        attach.attached, 1,
        "the accepted proposal must leave exactly one stored sentence (refused: {:?})",
        attach.last_code
    );

    // 8. Read the sentence back out of the side channel, by tick, and check it is intact.
    let rows = store
        .rows_for_tick(world_id(), proposal_tick(&session))
        .expect("the side channel answers");
    assert_eq!(rows.len(), 1, "one sentence at that tick, got {rows:?}");
    let row = &rows[0];
    eprintln!("--- stored row ---");
    eprintln!(
        "tick={} sequence={} proposal_id={} subject={} kind={} text_hash={} intact={}",
        row.tick.get(),
        row.sequence,
        row.proposal_id,
        row.subject,
        row.kind,
        row.text_hash
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        row.is_intact()
    );
    eprintln!("text: {}", row.text);
    assert!(
        row.is_intact(),
        "the stored hash must match the stored text"
    );
    assert_eq!(row.text, reply.text, "the sentence is stored verbatim");
    assert_eq!(row.kind, PROPOSAL_KIND_BEING_ACTION);
    assert!(
        row.text_hash.iter().any(|byte| *byte != 0),
        "a real text hash cannot be all zeroes"
    );
}

/// The tick the accepted proposal was observed at.
fn proposal_tick(session: &WorldSession<SqliteSaveSink>) -> Tick {
    session.tick()
}

// The two helpers below exist so this file compiles as a standalone integration test: they keep
// the `ProposalEnvelope` construction the unit tests use out of the real-model path, which builds
// its envelope through `proposal_from_response` like production does.
#[allow(dead_code)]
fn hand_built_envelope(session: &WorldSession<SqliteSaveSink>) -> ProposalEnvelope {
    let being = entity(EntityKind::Being, 1);
    let fingerprint = subject_fingerprint(session.world(), being).expect("the subject exists");
    ProposalEnvelope::new(
        ProposalId::new("narr-real-hand").expect("valid id"),
        session.world_id(),
        session.tick(),
        Tick::new(session.tick().get() + 50),
        ContextHash::from_bytes(fingerprint),
        Source::Model,
        being,
        KindId::new(PROPOSAL_KIND_BEING_ACTION).expect("valid kind"),
        Payload::new(BeingActionPayload::new(being, world_domain::BeingIntent::Forage).to_bytes()),
    )
    .expect("valid envelope")
}

#[allow(dead_code)]
const SANITY_TIMEOUT: Duration = Duration::from_secs(60);
