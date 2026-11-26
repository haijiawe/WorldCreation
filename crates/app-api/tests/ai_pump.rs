//! The AI pump's contract with the tick loop (§4.6, §4.7.1).
//!
//! Every test here fails if the pump starts *waiting* for the model, if a model failure
//! stops producing a local fallback, or if the counters stop describing what happened.
//! They drive the real `Workspace` against a real on-disk world; only the model port is a
//! stand-in, because a real backend is not part of this crate's contract.
//!
//! Timing is deliberately absent from the assertions: "did not block" is expressed as a
//! bounded number of operations plus a watchdog that only fires when a pump really hangs,
//! so a loaded machine cannot make these tests flaky.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use async_trait::async_trait;
use model_client::mock::MockModelPort;
use model_client::{
    CancelToken, FinishReason, Latency, ModelError, ModelHealth, ModelPort, ModelRequest,
    ModelResponse, Usage,
};
use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Revision, Tick, WorldId};
use world_sim::state::{Being, Location, Region, WorldMeta, WorldState, default_clock};
use world_sim::{WorldSession, default_registry};
use world_store::{SqliteSaveSink, WorldPaths};

use app_api::ai::AiModel;
use app_api::projection::ProjectionRequest;
use app_api::workspace::Workspace;
use app_api::{AiPumpReport, AiStatusDto};

const WORLD_ID_BYTE: u8 = 0x5a;
const WORLD_TICK: u64 = 2_500;
const WORLD_REVISION: u64 = 7;
const LATENCY_MS: u64 = 1_234;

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

fn request(world_id: &str, view: &str) -> ProjectionRequest {
    ProjectionRequest {
        world_id: world_id.to_string(),
        view: view.to_string(),
        cursor: None,
        limit: None,
    }
}

/// A data directory that removes itself, plus one world with two live beings and one dead.
struct Fixture {
    data_dir: std::path::PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "app-api-ai-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let data_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&data_dir).expect("create the temporary data dir");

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
            world_seed: 11,
            name: "Pumptest".to_string(),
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

// ------------------------------------------------------------------------------- ports

/// A model backend that never answers, and remembers where it was asked from.
///
/// This is the shape of a wedged llama-server: the call is accepted and then simply never
/// returns. Nothing in the pump may wait for it.
struct HangingPort {
    calls: Arc<AtomicU32>,
    threads: Arc<Mutex<Vec<String>>>,
}

impl HangingPort {
    fn new() -> (Self, Arc<AtomicU32>, Arc<Mutex<Vec<String>>>) {
        let calls = Arc::new(AtomicU32::new(0));
        let threads = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                calls: Arc::clone(&calls),
                threads: Arc::clone(&threads),
            },
            calls,
            threads,
        )
    }
}

#[async_trait]
impl ModelPort for HangingPort {
    async fn complete(
        &self,
        _request: ModelRequest,
        _cancel: CancelToken,
    ) -> Result<ModelResponse, ModelError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.threads.lock().expect("thread log").push(
            std::thread::current()
                .name()
                .unwrap_or("<unnamed>")
                .to_string(),
        );
        std::future::pending::<()>().await;
        unreachable!("the hung call never returns")
    }

    async fn health(&self) -> ModelHealth {
        ModelHealth::down("the test backend never answers")
    }
}

/// A backend that refuses every call the way an off/unreachable server does.
struct UnavailablePort {
    calls: Arc<AtomicU32>,
}

#[async_trait]
impl ModelPort for UnavailablePort {
    async fn complete(
        &self,
        _request: ModelRequest,
        _cancel: CancelToken,
    ) -> Result<ModelResponse, ModelError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(ModelError::Unavailable {
            detail: "the test backend is not running".to_string(),
        })
    }

    async fn health(&self) -> ModelHealth {
        ModelHealth::down("not running")
    }
}

/// One scripted reply with real usage and the backend's own latency reading.
fn model_response(text: &str, latency_ms: u64) -> Result<ModelResponse, ModelError> {
    Ok(ModelResponse {
        // The mock fills an empty id from the request it answers.
        request_id: String::new(),
        text: text.to_string(),
        usage: Usage {
            prompt_tokens: 40,
            completion_tokens: 6,
        },
        finish: FinishReason::Stop,
        model_id: "mock-model".to_string(),
        config_id: "mock-model@mock://local".to_string(),
        latency: Latency {
            enqueue_ms: 1,
            ttft_ms: 30,
            total_ms: latency_ms,
        },
    })
}

/// A backend that answers `text` for the next `replies` calls.
fn answering_model(text: &str, replies: usize) -> MockModelPort {
    let steps = (0..replies)
        .map(|_| model_response(text, LATENCY_MS))
        .collect();
    MockModelPort::new(steps)
}

// ------------------------------------------------------------------------------- helpers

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
        // The answer is produced on the AI thread; give it a turn without depending on how
        // long it takes on a loaded machine (the bound above is what makes this finite).
        std::thread::sleep(Duration::from_millis(2));
    }
    None
}

// --------------------------------------------------------------------------- behaviour 1

#[test]
fn pump_ai_returns_while_the_model_never_answers() {
    let fixture = Fixture::new("hangs");
    let mut workspace = fixture.workspace();
    let (port, calls, _threads) = HangingPort::new();

    workspace.set_ai_model(Some(AiModel::new(
        "hanging-model",
        Arc::new(port) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_enabled(true).expect("the queue turns on");

    // 64 ticks with a backend that never answers. A pump that waited for the answer would
    // never finish this loop at all; the watchdog below turns that into a failure instead
    // of a hang, and the assertions below are what actually define "did not block".
    let (done, finished) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        let mut last = AiPumpReport::default();
        for _ in 0..64 {
            last = workspace.pump_ai(Tick::new(WORLD_TICK + 1), 1);
        }
        let status = workspace.ai_status();
        done.send((last, status))
            .expect("the watchdog is listening");
        workspace
    });

    let (last, status) = finished
        .recv_timeout(Duration::from_secs(20))
        .expect("64 non-blocking pumps must finish even though the model never answers");
    let _workspace = handle.join().expect("the pump thread finishes");

    let calls = calls.load(Ordering::SeqCst);
    assert!(
        calls <= 2,
        "at most the in-flight budget (2) may reach the model, got {calls}"
    );
    assert_eq!(
        last.planned, 0,
        "the in-flight budget is already full, so later ticks plan nothing"
    );
    assert!(
        status.in_flight <= 2 && status.in_flight >= calls,
        "every call that reached the model is still counted in flight, {} vs {calls} calls",
        status.in_flight
    );
    assert_eq!(
        status.queued, 0,
        "nothing is left waiting to be handed over"
    );
}

// --------------------------------------------------------------------------- behaviour 2

#[test]
fn the_model_is_driven_from_the_dedicated_ai_thread() {
    let fixture = Fixture::new("thread");
    let mut workspace = fixture.workspace();
    let (port, calls, threads) = HangingPort::new();

    workspace.set_ai_model(Some(AiModel::new(
        "hanging-model",
        Arc::new(port) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_enabled(true).expect("the queue turns on");

    pump_until(
        &mut workspace,
        Tick::new(WORLD_TICK + 1),
        200,
        |_workspace, _report| calls.load(Ordering::SeqCst) > 0,
    )
    .expect("the pump must reach the model");

    let names = threads.lock().expect("thread log").clone();
    assert!(
        !names.is_empty() && names.iter().all(|name| name == "studio-ai-runtime"),
        "every model call must run on the dedicated ai thread, saw {names:?}"
    );
    assert_ne!(
        std::thread::current().name(),
        Some("studio-ai-runtime"),
        "and never on the tick thread"
    );
}

// --------------------------------------------------------------------------- behaviour 3

#[test]
fn an_unavailable_model_falls_back_and_keeps_the_reason() {
    let fixture = Fixture::new("degraded");
    let mut workspace = fixture.workspace();
    let calls = Arc::new(AtomicU32::new(0));

    workspace.set_ai_model(Some(AiModel::new(
        "dead-model",
        Arc::new(UnavailablePort {
            calls: Arc::clone(&calls),
        }) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_enabled(true).expect("the queue turns on");

    let report = pump_until(
        &mut workspace,
        Tick::new(WORLD_TICK + 1),
        400,
        |workspace, _report| workspace.ai_status().proposals_accepted != "0",
    )
    .expect("an unavailable model must still produce a decided proposal");

    let status = workspace.ai_status();
    assert!(
        calls.load(Ordering::SeqCst) > 0,
        "the model was actually asked before it failed"
    );
    assert_ne!(
        status.proposals_accepted, "0",
        "the fallback proposal must be applied by the simulation"
    );
    assert_eq!(
        status.mode, "degraded",
        "a failed model is degraded, not ready and not failing yet"
    );
    assert_eq!(
        status.last_error.as_deref(),
        Some("MODEL_UNAVAILABLE"),
        "the original error code must survive into the status"
    );
    assert!(
        report.accepted + report.rejected + report.expired <= report.submitted,
        "one tick can never decide more proposals than it submitted"
    );
    assert!(report.accepted >= 1, "the fallback was accepted");
}

// --------------------------------------------------------------------------- behaviour 4

#[test]
fn a_saturated_queue_counts_drops_and_sends_nothing() {
    let fixture = Fixture::new("drops");
    let mut workspace = fixture.workspace();
    let (port, calls, _threads) = HangingPort::new();

    // One request per tick with room for two in flight: the first subject is planned, the
    // second is over the per-tick budget. Every later pump in the same tick is refused too
    // (duplicate, then budget), and none of it may reach the model.
    let settings = world_ai::queue::AiQueueSettings {
        max_in_flight: 2,
        max_requests_per_tick: 1,
        ..world_ai::queue::AiQueueSettings::default()
    };
    workspace
        .set_ai_queue_settings(settings)
        .expect("the test limits are valid");
    workspace.set_ai_model(Some(AiModel::new(
        "hanging-model",
        Arc::new(port) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_enabled(true).expect("the queue turns on");

    let tick = Tick::new(WORLD_TICK + 1);
    let first = pump_until(&mut workspace, tick, 200, |_workspace, report| {
        report.planned > 0
    })
    .expect("the first tick must plan");
    assert_eq!(first.planned, 1, "the per-tick budget allows exactly one");
    assert!(
        calls.load(Ordering::SeqCst) <= 1,
        "only the planned request may reach the model"
    );
    assert_ne!(
        workspace.ai_status().requests_dropped,
        "0",
        "the refused subject must be counted as a drop"
    );

    // Same tick: the pending subject is a duplicate and the second subject is over the
    // per-tick budget. Both are drops, and neither may reach the model.
    let mut dropped_reports = Vec::new();
    for _ in 0..8 {
        dropped_reports.push(workspace.pump_ai(tick, 1));
    }
    let status = workspace.ai_status();
    assert!(
        calls.load(Ordering::SeqCst) <= 1,
        "a refused plan must not reach the model"
    );
    assert!(
        status.requests_dropped != "0",
        "the queue must count what it refused, saw {:?}",
        status.requests_dropped
    );
    assert!(
        dropped_reports.iter().all(|report| report.planned == 0),
        "nothing may be planned while the budget is spent"
    );
    assert_eq!(
        status.in_flight, 1,
        "the one sent request is still in flight"
    );
}

// --------------------------------------------------------------------------- behaviour 6

#[test]
fn counters_stay_consistent_and_the_queue_drains() {
    let fixture = Fixture::new("counters");
    let mut workspace = fixture.workspace();

    // A backend that answers properly: a JSON intent, a non-empty completion, and its own
    // latency reading (the only latency the pump is allowed to report).
    workspace.set_ai_model(Some(AiModel::new(
        "mock-model",
        Arc::new(answering_model("{\"intent\":\"forage\"}", 16)),
    )));
    workspace.set_ai_enabled(true).expect("the queue turns on");

    let tick = Tick::new(WORLD_TICK + 1);
    let mut reports = Vec::new();
    let mut drained = false;
    for _ in 0..400 {
        reports.push(workspace.pump_ai(tick, 1));
        let status = workspace.ai_status();
        if status.in_flight == 0 && status.proposals_accepted != "0" {
            drained = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(drained, "the answered requests must drain");

    let status = workspace.ai_status();
    assert_eq!(status.mode, "ready", "an answering model is ready");
    assert_eq!(
        status.in_flight, 0,
        "in_flight returns to zero once drained"
    );
    assert_eq!(status.queued, 0, "queued returns to zero once drained");
    assert!(
        status.proposals_accepted != "0",
        "the answered intent must become a proposal"
    );
    assert!(status.last_error.is_none(), "a good answer leaves no error");
    assert_eq!(
        status.last_latency_ms,
        Some(LATENCY_MS),
        "the reported latency is the backend's own reading, widened to u64"
    );

    let accepted: u64 = status
        .proposals_accepted
        .parse()
        .expect("a decimal counter");
    let rejected: u64 = status
        .proposals_rejected
        .parse()
        .expect("a decimal counter");
    let expired: u64 = status.proposals_expired.parse().expect("a decimal counter");
    assert!(
        accepted + rejected + expired > 0,
        "the counters must describe the work that happened"
    );

    // Every tick decides at most what it submitted, and the lifetime decisions can never
    // outrun the lifetime submissions.
    let mut submitted = 0_u64;
    for report in &reports {
        assert!(
            report.accepted + report.rejected + report.expired <= report.submitted,
            "a tick decided more proposals than it submitted: {report:?}"
        );
        submitted += u64::from(report.submitted);
    }
    assert!(submitted > 0, "the run really did submit proposals");
    assert!(
        accepted + rejected + expired <= submitted,
        "lifetime decisions ({}) outran lifetime submissions ({submitted})",
        accepted + rejected + expired
    );
}

// ---------------------------------------------------------------- disabled and empty

#[test]
fn a_disabled_pump_never_touches_the_model() {
    let fixture = Fixture::new("disabled");
    let mut workspace = fixture.workspace();
    let calls = Arc::new(AtomicU32::new(0));

    workspace.set_ai_model(Some(AiModel::new(
        "dead-model",
        Arc::new(UnavailablePort {
            calls: Arc::clone(&calls),
        }) as Arc<dyn ModelPort>,
    )));

    for _ in 0..16 {
        let report = workspace.pump_ai(Tick::new(WORLD_TICK + 1), 1);
        assert_eq!(report.planned, 0, "a disabled pump plans nothing");
        assert_eq!(report.completed, 0, "a disabled pump drains nothing");
    }

    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "the model must not be asked while AI is off"
    );
    assert_eq!(workspace.ai_status().mode, "disabled");
}

#[test]
fn a_workspace_with_no_world_open_reports_zero_and_never_panics() {
    let mut workspace = Workspace::new();
    workspace.set_ai_enabled(true).expect("the queue turns on");

    let report = workspace.pump_ai(Tick::new(1), 1);
    assert_eq!(report, AiPumpReport::default(), "no world, no work");
    assert_eq!(workspace.ai_status().mode, "no_model");
}

#[test]
fn a_pump_with_no_model_never_plans_and_says_no_model() {
    let fixture = Fixture::new("nomodel");
    let mut workspace = fixture.workspace();
    let status = workspace.set_ai_enabled(true).expect("the queue turns on");

    assert!(status.enabled);
    assert_eq!(status.mode, "no_model");
    for _ in 0..8 {
        let report = workspace.pump_ai(Tick::new(WORLD_TICK + 1), 1);
        assert_eq!(report.planned, 0, "there is no backend to plan against");
    }
    assert_eq!(workspace.ai_status().requests_dropped, "0");
}

// ------------------------------------------------------------------- the answered path

#[test]
fn a_forage_intent_from_the_model_reaches_the_simulation() {
    // The accepted intent is the visible effect of the whole path: the reply is parsed,
    // the proposal is built from the plan-time context, and the simulation takes it.
    let fixture = Fixture::new("intent");
    let mut workspace = fixture.workspace();
    workspace.set_ai_model(Some(AiModel::new(
        "mock-model",
        Arc::new(answering_model("{\"intent\":\"forage\"}", 16)),
    )));
    workspace.set_ai_enabled(true).expect("the queue turns on");

    let report = pump_until(
        &mut workspace,
        Tick::new(WORLD_TICK + 1),
        400,
        |workspace, _report| workspace.ai_status().proposals_accepted != "0",
    )
    .expect("the model's intent must be accepted");

    assert!(
        report.submitted >= 1,
        "the tick that decided the proposal must report a submission"
    );
    assert!(report.accepted >= 1, "the model's proposal was applied");
    assert_eq!(report.rejected, 0, "a fresh context is never stale");
    assert_eq!(report.expired, 0, "a fresh context is never expired");
}

#[test]
fn an_intent_outside_the_legal_set_falls_back_instead_of_failing() {
    let fixture = Fixture::new("illegal");
    let mut workspace = fixture.workspace();
    // `teleport` is not a `BeingIntent`; the proposal layer must refuse it and the pump
    // must answer with a local fallback rather than dropping the subject's turn.
    workspace.set_ai_model(Some(AiModel::new(
        "mock-model",
        Arc::new(answering_model("{\"intent\":\"teleport\"}", 16)),
    )));
    workspace.set_ai_enabled(true).expect("the queue turns on");

    pump_until(
        &mut workspace,
        Tick::new(WORLD_TICK + 1),
        400,
        |workspace, _report| workspace.ai_status().proposals_accepted != "0",
    )
    .expect("an unusable reply must still end in a decided proposal");

    let status = workspace.ai_status();
    assert_eq!(status.mode, "degraded", "the model's reply was unusable");
    assert!(
        status
            .last_error
            .as_deref()
            .is_some_and(|code| code.starts_with("AI_")),
        "the proposal layer's own code must be recorded, saw {:?}",
        status.last_error
    );
}

#[test]
fn the_status_shape_is_the_frozen_one() {
    // The UI decodes these names and types, and `just generate` exports them; a rename
    // here is a breaking change (§4.7.1).
    let workspace = Workspace::new();
    let status = workspace.ai_status();
    let json = serde_json::to_value(&status).expect("the status is serializable");

    let object = json.as_object().expect("the status is a JSON object");
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec![
            "enabled",
            "in_flight",
            "last_error",
            "last_latency_ms",
            "mode",
            "model_id",
            "proposals_accepted",
            "proposals_expired",
            "proposals_rejected",
            "queued",
            "requests_dropped",
        ],
        "the wire shape of AiStatusDto is frozen"
    );

    assert_eq!(json["enabled"], serde_json::json!(false));
    assert_eq!(json["mode"], serde_json::json!("disabled"));
    assert_eq!(json["queued"], serde_json::json!(0));
    assert_eq!(json["in_flight"], serde_json::json!(0));
    for counter in [
        "proposals_accepted",
        "proposals_rejected",
        "proposals_expired",
        "requests_dropped",
    ] {
        assert_eq!(
            json[counter],
            serde_json::json!("0"),
            "{counter} must be a decimal string, not a number"
        );
    }
    assert!(json["last_error"].is_null());
    assert!(json["model_id"].is_null());
    assert!(json["last_latency_ms"].is_null());
}

#[test]
fn a_populated_latency_crosses_the_wire_as_a_number() {
    // §4.7.1 pins two different shapes on the same object: the four lifetime counters
    // are decimal strings, but the latency reading is a JSON number. A null reading
    // serialises to `null` whatever the field does, so pinning it needs a real value.
    let status = AiStatusDto {
        last_latency_ms: Some(2_138),
        ..Workspace::new().ai_status()
    };
    let json = serde_json::to_value(&status).expect("the status is serializable");

    assert!(
        json["last_latency_ms"].is_number(),
        "last_latency_ms must be a JSON number, got {}",
        json["last_latency_ms"]
    );
    assert_eq!(json["last_latency_ms"], serde_json::json!(2_138_u64));
    for counter in [
        "proposals_accepted",
        "proposals_rejected",
        "proposals_expired",
        "requests_dropped",
    ] {
        assert_eq!(
            json[counter],
            serde_json::json!("0"),
            "{counter} must stay a decimal string on the same object"
        );
    }
}
