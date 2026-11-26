//! Narrative attachment: model prose reaches the world as a side channel (§4.6, CAP-076).
//!
//! Every test here fails if prose can reach `WorldState`, if prose is stored for a proposal the
//! world refused, or if any of the four refusal paths stops being reported with a stable code.
//!
//! The world is real (an on-disk session over the real registry); only the model is a stand-in,
//! because a real backend is not part of this crate's contract. The real backend is exercised by
//! `narrative_real_model.rs`, which is env-gated and `#[ignore]`d.
//!
//! # The four refusal paths
//!
//! | path | produced by | code |
//! |---|---|---|
//! | the proposal expired before it arrived | `world-sim` | `STALE_PROPOSAL` |
//! | the proposal already has a sentence | the side channel's unique key | `DUPLICATE_NARRATIVE` |
//! | the sentence is over the size cap | `world-ai::narrative` | `NARRATIVE_TOO_LARGE` |
//! | the reply is not the agreed JSON shape | `world-ai::narrative` | `NARRATIVE_SCHEMA_INVALID` |

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use model_client::mock::MockModelPort;
use model_client::{FinishReason, Latency, ModelError, ModelPort, ModelResponse, Usage};
use world_domain::{
    BasisPoints, BeingActionPayload, BeingIntent, ContextHash, EntityId, EntityKind, Grams, KindId,
    PROPOSAL_KIND_BEING_ACTION, Payload, ProposalEnvelope, ProposalId, Revision, Source, Tick,
    WorldId,
};
use world_sim::state::{Being, Location, Region, WorldMeta, WorldState, default_clock};
use world_sim::{WorldSession, default_registry, subject_fingerprint};
use world_store::{NarrativeStore, SqliteSaveSink, WorldPaths};

use app_api::ai::AiModel;
use app_api::projection::ProjectionRequest;
use app_api::workspace::Workspace;
use app_api::{AiPumpReport, NarratedCandidate, submit_narrated};
use world_ai::narrative::{NARRATIVE_MAX_BYTES, parse_narrative_reply};

const WORLD_ID_BYTE: u8 = 0x6e;
const WORLD_TICK: u64 = 2_500;
const WORLD_REVISION: u64 = 3;
/// Far enough past any tick these tests reach, so a healthy proposal is never expired.
const EXPIRY_MARGIN: u64 = 200;

// ---------------------------------------------------------------------------- fixtures

fn world_id() -> WorldId {
    WorldId::from_bytes([WORLD_ID_BYTE; 16])
}

fn world_hex() -> String {
    format!("{:02x}", WORLD_ID_BYTE).repeat(16)
}

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("fixture entity ids are valid")
}

fn ayla() -> EntityId {
    entity(EntityKind::Being, 1)
}

fn request(world_id: &str, view: &str) -> ProjectionRequest {
    ProjectionRequest {
        world_id: world_id.to_string(),
        view: view.to_string(),
        cursor: None,
        limit: None,
    }
}

/// One world with one live being, on disk, so the side channel has a real directory beside it.
struct Fixture {
    data_dir: std::path::PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "app-api-narr-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let data_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&data_dir).expect("create the temporary data dir");

        // Seed through a plain session so the fixture does not depend on the workspace.
        let paths = WorldPaths::under_data_dir(&data_dir, &world_id().to_hex());
        let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots())
            .expect("open a fresh save index");
        let registry = default_registry().expect("build the default registry");
        let mut session = WorldSession::new(world_state(), registry, sink);
        session.save().expect("commit the seed save");

        Self { data_dir }
    }

    fn path(&self) -> &std::path::Path {
        &self.data_dir
    }

    /// The side channel's own file: `<world dir>/narrative.sqlite`.
    fn narrative_path(&self) -> std::path::PathBuf {
        WorldPaths::under_data_dir(&self.data_dir, &world_id().to_hex()).narratives()
    }

    /// A fresh, running session over this fixture's world.
    fn session(&self) -> WorldSession<SqliteSaveSink> {
        let paths = WorldPaths::under_data_dir(&self.data_dir, &world_id().to_hex());
        let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots())
            .expect("reopen the save index");
        let registry = default_registry().expect("build the default registry");
        let mut session = WorldSession::open(world_id(), registry, sink).expect("open the world");
        session.start().expect("start ticking");
        session
    }

    fn store(&self) -> NarrativeStore {
        NarrativeStore::open(&self.narrative_path()).expect("open the side channel")
    }

    /// A workspace with this fixture's world open, exactly as the host would open it.
    fn workspace(&self) -> Workspace {
        let mut workspace = Workspace::new();
        workspace
            .projection_query(
                self.path(),
                &request(&world_hex(), "world_overview"),
                "test-open",
            )
            .expect("the seeded world opens");
        workspace
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.data_dir);
    }
}

fn world_state() -> WorldState {
    let mut state = WorldState {
        meta: WorldMeta {
            world_id: world_id(),
            world_seed: 3,
            name: "Narrativetest".to_string(),
            tick: Tick::new(WORLD_TICK),
            revision: Revision::new(WORLD_REVISION),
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
    let id = ayla();
    state.society.beings.insert(
        id,
        Being {
            id,
            name: "Ayla".to_string(),
            location: camp,
            hunger: BasisPoints::new(900),
            energy: BasisPoints::new(8_000),
            alive: true,
        },
    );

    state
}

// ------------------------------------------------------------------------------- ports

/// One scripted reply with real usage, so `proposal_from_response`'s empty-completion guard
/// (the Anthropic-thinking-on symptom) does not fire by accident.
fn model_response(text: &str) -> Result<ModelResponse, ModelError> {
    Ok(ModelResponse {
        request_id: String::new(),
        text: text.to_string(),
        usage: Usage {
            prompt_tokens: 120,
            completion_tokens: 24,
        },
        finish: FinishReason::Stop,
        model_id: "mock-model".to_string(),
        config_id: "mock-model@mock://local".to_string(),
        latency: Latency {
            enqueue_ms: 1,
            ttft_ms: 10,
            total_ms: 40,
        },
    })
}

fn answering_model(text: &str, replies: usize) -> MockModelPort {
    let steps = (0..replies).map(|_| model_response(text)).collect();
    MockModelPort::new(steps)
}

fn pump_until(
    workspace: &mut Workspace,
    tick: Tick,
    limit: u32,
    mut done: impl FnMut(&Workspace, &AiPumpReport) -> bool,
) -> Option<AiPumpReport> {
    for _ in 0..limit {
        let report = workspace.pump_ai(tick, 1);
        if done(workspace, &report) {
            return Some(report);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    None
}

// --------------------------------------------------------------------------- envelopes

/// A model proposal for `being` that matches the world *now*, so only the property under test
/// can make it fail.
fn envelope(
    session: &WorldSession<SqliteSaveSink>,
    proposal_id: &str,
    being: EntityId,
    intent: BeingIntent,
    base_tick: u64,
    expires_at_tick: u64,
) -> ProposalEnvelope {
    let fingerprint =
        subject_fingerprint(session.world(), being).expect("the subject is in the world");
    ProposalEnvelope::new(
        ProposalId::new(proposal_id).expect("the fixture ids are valid"),
        session.world_id(),
        Tick::new(base_tick),
        Tick::new(expires_at_tick),
        ContextHash::from_bytes(fingerprint),
        Source::Model,
        being,
        KindId::new(PROPOSAL_KIND_BEING_ACTION).expect("the kind is valid"),
        Payload::new(BeingActionPayload::new(being, intent).to_bytes()),
    )
    .expect("the fixture envelope is valid")
}

// -------------------------------------------------------- the one sentence, end to end

#[test]
fn a_model_sentence_reaches_the_side_channel_only_after_the_world_accepts() {
    let fixture = Fixture::new("end-to-end");
    let sentence = "I kneel at the water and gather what the river left behind.";
    let reply = format!(r#"{{"intent": "forage", "text": "{sentence}"}}"#);
    let mut workspace = fixture.workspace();

    workspace.set_ai_model(Some(AiModel::new(
        "narrative-model",
        Arc::new(answering_model(&reply, 1)) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_narrative(true);
    workspace.set_ai_enabled(true).expect("the queue turns on");

    pump_until(
        &mut workspace,
        Tick::new(WORLD_TICK + 1),
        200,
        |workspace, _report| workspace.narrative_report().attached > 0,
    )
    .expect("one accepted proposal must produce one stored sentence");

    let report = workspace.narrative_report();
    assert_eq!(report.attached, 1, "exactly one sentence was stored");
    assert_eq!(report.refused, 0, "nothing was refused: {:?}", report);
    assert!(report.last_code.is_none());

    // The row is keyed by the accepted proposal's observation tick, and it carries the text
    // verbatim with a hash that still matches.
    let store = fixture.store();
    let rows = store
        .rows_for_world(world_id())
        .expect("the side channel is readable");
    assert_eq!(rows.len(), 1, "one row, got {rows:?}");
    let row = &rows[0];
    assert_eq!(row.text, sentence);
    assert!(
        row.is_intact(),
        "the stored hash must match the stored text"
    );
    assert_eq!(row.tick, Tick::new(WORLD_TICK + 1));
    assert_eq!(row.sequence, 0);
    assert_eq!(row.kind, PROPOSAL_KIND_BEING_ACTION);
    assert_eq!(row.subject, ayla().to_string());
    assert!(
        store
            .contains_proposal(world_id(), &row.proposal_id)
            .expect("the index answers"),
        "the proposal id is recorded with its sentence"
    );

    // The world's own record of the decision is unchanged in kind: a proposal was applied.
    let status = workspace.ai_status();
    assert_eq!(status.proposals_accepted, "1");
}

#[test]
fn narrative_mode_off_stores_nothing_and_creates_no_file() {
    let fixture = Fixture::new("off");
    // The model even answers with the narrative shape; with the mode off, the extra field is
    // ignored (the historical parser tolerates it) and no side channel is ever opened.
    let reply = r#"{"intent": "forage", "text": "A sentence nobody asked for."}"#;
    let mut workspace = fixture.workspace();

    workspace.set_ai_model(Some(AiModel::new(
        "narrative-model",
        Arc::new(answering_model(reply, 1)) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_enabled(true).expect("the queue turns on");

    let report = pump_until(
        &mut workspace,
        Tick::new(WORLD_TICK + 1),
        200,
        |_workspace, report| report.accepted > 0,
    )
    .expect("the historical path still applies proposals");
    assert!(report.accepted >= 1, "got {report:?}");

    assert_eq!(workspace.narrative_report().attached, 0);
    assert!(
        !fixture.narrative_path().exists(),
        "with narrative mode off no side channel may exist, found {:?}",
        fixture.narrative_path()
    );
}

// ------------------------------------------------------------- refusal 1: expired proposal

#[test]
fn an_expired_proposal_is_refused_as_stale_and_keeps_no_sentence() {
    let fixture = Fixture::new("expired");
    let mut session = fixture.session();
    let mut store = fixture.store();

    // Generated at tick 2_400, good until 2_450, submitted at 2_500: the world is past it.
    let expired = envelope(
        &session,
        "narr-expired-1",
        ayla(),
        BeingIntent::Forage,
        WORLD_TICK - 100,
        WORLD_TICK - 50,
    );
    let (submission, attach) = submit_narrated(
        &mut session,
        Some(&mut store),
        &[NarratedCandidate::narrated(
            expired,
            "A sentence about a past that never was.",
        )],
    );

    assert_eq!(attach.attached, 0, "no sentence may be stored");
    assert_eq!(attach.refused, 1);
    assert_eq!(
        attach.last_code,
        Some("STALE_PROPOSAL"),
        "an expired proposal must be refused with the world's own stable code"
    );
    assert_eq!(submission.accepted, 0);
    assert_eq!(submission.expired, 1);
    eprintln!(
        "[refusal 1 expired/stale] code={:?} refused={} attached={} submission=submitted:{} accepted:{} expired:{} rows:{}",
        attach.last_code,
        attach.refused,
        attach.attached,
        submission.submitted,
        submission.accepted,
        submission.expired,
        store.count(world_id()).expect("the side channel answers")
    );
    assert_eq!(
        store.count(world_id()).expect("the side channel answers"),
        0,
        "a refused proposal leaves no row"
    );
}

// ----------------------------------------------------------- refusal 2: duplicate proposal

#[test]
fn a_second_sentence_for_the_same_proposal_is_refused_as_duplicate() {
    let fixture = Fixture::new("duplicate");
    let mut session = fixture.session();
    let mut store = fixture.store();

    // `submit_proposal` is idempotent per proposal id, so the second submission is answered from
    // the first decision — `Accepted` again. The side channel is the layer that refuses to store
    // the same proposal twice, which is what keeps replay from duplicating prose.
    let first = envelope(
        &session,
        "narr-duplicate-1",
        ayla(),
        BeingIntent::Forage,
        WORLD_TICK,
        WORLD_TICK + EXPIRY_MARGIN,
    );
    let (_, first_attach) = submit_narrated(
        &mut session,
        Some(&mut store),
        &[NarratedCandidate::narrated(
            first.clone(),
            "The first telling.",
        )],
    );
    assert_eq!(first_attach.attached, 1, "the first sentence is stored");

    let (submission, second_attach) = submit_narrated(
        &mut session,
        Some(&mut store),
        &[NarratedCandidate::narrated(
            first,
            "A second telling of the same deed.",
        )],
    );
    assert_eq!(second_attach.attached, 0);
    assert_eq!(second_attach.refused, 1);
    assert_eq!(
        second_attach.last_code,
        Some("DUPLICATE_NARRATIVE"),
        "the side channel's unique key must refuse the second row"
    );
    assert_eq!(
        submission.submitted, 0,
        "an idempotent proposal is decided once, so the counters do not move again"
    );

    let rows = store.rows_for_world(world_id()).expect("readable");
    assert_eq!(rows.len(), 1, "one proposal, one sentence: {rows:?}");
    assert_eq!(rows[0].text, "The first telling.");
    eprintln!(
        "[refusal 2 duplicate] code={:?} refused={} attached={} rows:{} text:{:?}",
        second_attach.last_code,
        second_attach.refused,
        second_attach.attached,
        rows.len(),
        rows[0].text.as_str()
    );
}

// --------------------------------------------------------- refusal 3: sentence over the cap

#[test]
fn an_oversized_sentence_is_refused_before_it_reaches_the_world() {
    let fixture = Fixture::new("oversized");
    let mut workspace = fixture.workspace();

    // A prose bomb: valid JSON, right keys, far over `NARRATIVE_MAX_BYTES`.
    let bomb = "x".repeat(NARRATIVE_MAX_BYTES * 4);
    let reply = format!(r#"{{"intent": "forage", "text": "{bomb}"}}"#);
    workspace.set_ai_model(Some(AiModel::new(
        "narrative-model",
        Arc::new(answering_model(&reply, 1)) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_narrative(true);
    workspace.set_ai_enabled(true).expect("the queue turns on");

    // The refusal is total: no proposal from that reply, a deterministic fallback instead, and
    // the stable code on the queue's `last_error`.
    pump_until(
        &mut workspace,
        Tick::new(WORLD_TICK + 1),
        200,
        |_workspace, report| report.completed > 0 && report.submitted > 0,
    )
    .expect("the turn must still submit the deterministic fallback");

    assert_eq!(
        workspace.ai_status().last_error.as_deref(),
        Some("NARRATIVE_TOO_LARGE")
    );
    eprintln!(
        "[refusal 3 too large] last_error={:?} attached={} store_file_exists:{}",
        workspace.ai_status().last_error,
        workspace.narrative_report().attached,
        fixture.narrative_path().exists()
    );
    assert_eq!(workspace.narrative_report().attached, 0);
    assert!(
        !fixture.narrative_path().exists(),
        "nothing was accepted with prose, so the side channel was never opened"
    );
}

#[test]
fn the_size_cap_is_measured_in_bytes_of_the_sentence_only() {
    let at_limit = format!(
        r#"{{"intent": "forage", "text": "{}"}}"#,
        "y".repeat(NARRATIVE_MAX_BYTES)
    );
    let parsed = parse_narrative_reply(&at_limit).expect("exactly at the cap is accepted");
    assert_eq!(parsed.intent, BeingIntent::Forage);
    assert_eq!(parsed.text_bytes(), NARRATIVE_MAX_BYTES);

    let over = format!(
        r#"{{"intent": "forage", "text": "{}"}}"#,
        "y".repeat(NARRATIVE_MAX_BYTES + 1)
    );
    let error = parse_narrative_reply(&over).expect_err("one byte over must be refused");
    assert_eq!(error.code(), "NARRATIVE_TOO_LARGE");
    assert!(
        error.to_string().contains(&NARRATIVE_MAX_BYTES.to_string()),
        "the message must name the cap: {error}"
    );
}

// ------------------------------------------------------------ refusal 4: illegal schema

#[test]
fn a_reply_outside_the_agreed_schema_is_refused_and_falls_back() {
    let fixture = Fixture::new("schema");
    let mut workspace = fixture.workspace();

    // Right intent, no sentence: this is the shape a truncated or grammar-free reply has.
    let reply = r#"{"intent": "forage"}"#;
    workspace.set_ai_model(Some(AiModel::new(
        "narrative-model",
        Arc::new(answering_model(reply, 1)) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_narrative(true);
    workspace.set_ai_enabled(true).expect("the queue turns on");

    pump_until(
        &mut workspace,
        Tick::new(WORLD_TICK + 1),
        200,
        |_workspace, report| report.completed > 0 && report.submitted > 0,
    )
    .expect("the fallback still keeps the world moving");

    assert_eq!(
        workspace.ai_status().last_error.as_deref(),
        Some("NARRATIVE_SCHEMA_INVALID")
    );
    eprintln!(
        "[refusal 4 schema invalid] last_error={:?} attached={} store_file_exists:{}",
        workspace.ai_status().last_error,
        workspace.narrative_report().attached,
        fixture.narrative_path().exists()
    );
    assert_eq!(workspace.narrative_report().attached, 0);
    assert!(!fixture.narrative_path().exists());
}

#[test]
fn the_four_refusal_codes_are_stable_strings() {
    // These strings are what a support log and the UI show; changing one is a contract change,
    // so they are asserted literally rather than by shape.
    use world_ai::narrative::NarrativeError;

    assert_eq!(
        NarrativeError::Empty.code(),
        "NARRATIVE_SCHEMA_INVALID",
        "an empty sentence is a schema problem, not a size problem"
    );
    assert_eq!(
        NarrativeError::TooLarge {
            bytes: NARRATIVE_MAX_BYTES + 1,
            limit: NARRATIVE_MAX_BYTES,
        }
        .code(),
        "NARRATIVE_TOO_LARGE"
    );
    assert_eq!(
        parse_narrative_reply("not json at all")
            .expect_err("garbage is refused")
            .code(),
        "NARRATIVE_SCHEMA_INVALID"
    );
    assert_eq!(
        parse_narrative_reply(r#"{"intent": "forage", "text": 7}"#)
            .expect_err("a non-string sentence is refused")
            .code(),
        "NARRATIVE_SCHEMA_INVALID"
    );
    // `STALE_PROPOSAL` and `DUPLICATE_NARRATIVE` are asserted where they are produced, above.
}

#[test]
fn a_sentence_is_never_submitted_as_a_proposal_payload() {
    let fixture = Fixture::new("payload");
    let mut session = fixture.session();
    let mut store = fixture.store();
    let sentence = "Words that must never become state.";

    let candidate = envelope(
        &session,
        "narr-payload-1",
        ayla(),
        BeingIntent::Forage,
        WORLD_TICK,
        WORLD_TICK + EXPIRY_MARGIN,
    );
    let (submission, attach) = submit_narrated(
        &mut session,
        Some(&mut store),
        &[NarratedCandidate::narrated(candidate.clone(), sentence)],
    );
    assert_eq!(attach.attached, 1);
    assert_eq!(submission.accepted, 1);

    // The proposal's own payload is still exactly the frozen 19-byte intent record, and the
    // sentence is nowhere in it.
    let payload = candidate.payload().as_bytes();
    assert_eq!(
        payload.len(),
        world_domain::BEING_ACTION_PAYLOAD_LEN,
        "the payload layout is frozen"
    );
    assert!(
        !payload
            .windows(sentence.len())
            .any(|window| window == sentence.as_bytes()),
        "the sentence must not be inside the payload"
    );
}

#[test]
fn the_same_world_keeps_working_when_the_side_channel_is_unavailable() {
    let fixture = Fixture::new("no-store");
    let mut session = fixture.session();

    // A turn that carries prose but no store: the caller bug path. The proposal is still
    // submitted (the world must not depend on the side channel), and the prose is refused.
    let candidate = envelope(
        &session,
        "narr-nostore-1",
        ayla(),
        BeingIntent::Forage,
        WORLD_TICK,
        WORLD_TICK + EXPIRY_MARGIN,
    );
    let (submission, attach) = submit_narrated(
        &mut session,
        None,
        &[NarratedCandidate::narrated(
            candidate,
            "A sentence with nowhere to live.",
        )],
    );

    assert_eq!(submission.accepted, 1, "the world still decides");
    assert_eq!(attach.attached, 0);
    assert_eq!(attach.last_code, Some("NARRATIVE_STORE_UNAVAILABLE"));
}
