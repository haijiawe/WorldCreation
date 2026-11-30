//! Saving, loading and replaying must never reach the model (§4.6).
//!
//! 模型只能通过这个泵抵达。本测试用最直接的方式把它钉住：
//! 它统计 mock port 实际收到的调用，先证明一次正常的
//! tick *does* call it, and then asserting that a full save + load + replay sequence
//! 运行什么都不改变。如果哪条回放路径长出了一次模型调用，计数就会移动，而这个
//! 测试就会失败。

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use model_client::{CancelToken, ModelError, ModelHealth, ModelPort, ModelRequest, ModelResponse};
use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Revision, Tick, WorldId};
use world_sim::state::{Being, Location, Region, WorldMeta, WorldState, default_clock};
use world_sim::{WorldSession, default_registry};
use world_store::{SqliteSaveSink, WorldPaths};

use app_api::ai::AiModel;
use app_api::projection::ProjectionRequest;
use app_api::workspace::Workspace;

const WORLD_ID_BYTE: u8 = 0x5a;
const WORLD_TICK: u64 = 2_500;
const WORLD_REVISION: u64 = 7;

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

struct Fixture {
    data_dir: std::path::PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "app-api-ai-isolation-{label}-{}-{}",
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

    /// A session opened from the save on disk — the save/load/replay path itself.
    fn session(&self) -> WorldSession<SqliteSaveSink> {
        let paths = WorldPaths::under_data_dir(self.path(), &world_id().to_hex());
        let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots())
            .expect("open the existing save index");
        let registry = default_registry().expect("build the default registry");
        WorldSession::open(world_id(), registry, sink).expect("open the saved world")
    }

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
            name: "Isolation".to_string(),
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
    for (counter, name) in [(1_u128, "Ayla"), (2, "Borin")] {
        let id = entity(EntityKind::Being, counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: name.to_string(),
                location: camp,
                hunger: BasisPoints::new(900),
                energy: BasisPoints::new(8_000),
                alive: true,
            },
        );
    }

    state
}

/// 一个从不回答、但会统计被问了多少次的后端。
struct CountingPort {
    calls: Arc<AtomicU32>,
}

#[async_trait]
impl ModelPort for CountingPort {
    async fn complete(
        &self,
        _request: ModelRequest,
        _cancel: CancelToken,
    ) -> Result<ModelResponse, ModelError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(ModelError::Unavailable {
            detail: "the isolation fixture never answers".to_string(),
        })
    }

    async fn health(&self) -> ModelHealth {
        ModelHealth::down("the isolation fixture never answers")
    }
}

#[test]
fn saving_loading_and_replaying_never_asks_the_model() {
    let fixture = Fixture::new("save-load-replay");
    let mut workspace = fixture.workspace();
    let calls = Arc::new(AtomicU32::new(0));

    workspace.set_ai_model(Some(AiModel::new(
        "counting-model",
        Arc::new(CountingPort {
            calls: Arc::clone(&calls),
        }) as Arc<dyn ModelPort>,
    )));
    workspace.set_ai_enabled(true).expect("the queue turns on");

    // 先证明泵确实驱动了这个 port：没有这一步，下面那个“零调用”
    // 只会证明 port 根本没被接上。把泵推进一个 tick 直到队列
    // is quiet: every planned call has been answered (and drained), and the per-tick budget
    // 耗尽，这样本 tick 便无法再规划任何调用。
    let tick = Tick::new(WORLD_TICK + 1);
    let mut quiescent = false;
    for _ in 0..400 {
        workspace.pump_ai(tick, 1);
        let status = workspace.ai_status();
        if status.in_flight == 0 && status.queued == 0 && calls.load(Ordering::SeqCst) > 0 {
            quiescent = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        quiescent,
        "the fixture is only meaningful if a tick really reaches the model"
    );

    let baseline = calls.load(Ordering::SeqCst);
    assert!(baseline > 0);

    // The whole save / load / replay path, on the same data directory the workspace holds
    // 打开。其中任何东西都不得触及模型。
    let mut session = fixture.session();
    session.save().expect("save the current state");
    session
        .start()
        .expect("start the session so it can advance");
    session.advance(4).expect("advance four ticks");
    session
        .replay_to(Tick::new(WORLD_TICK + 2))
        .expect("replay two of those ticks against the recorded trace");
    session.save().expect("save again, creating a generation");
    session
        .load_previous()
        .expect("load the previous generation");
    session
        .load_generation(1)
        .expect("load the first generation");
    session.save().expect("save the reloaded state");

    // 通过 workspace 的读取同样无害，而关闭世界也绝不能
    // 唤醒模型。
    workspace
        .projection_query(
            fixture.path(),
            &request(&world_hex(), "world_overview"),
            "test-read",
        )
        .expect("the world still projects after being reloaded elsewhere");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        baseline,
        "save, load and replay must perform no model calls"
    );

    workspace.stop();
    let report = workspace.pump_ai(Tick::new(WORLD_TICK + 2), 1);
    assert_eq!(
        report.planned, 0,
        "a closed world plans nothing, whatever the AI setting is"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        baseline,
        "closing the world must not wake the model"
    );
}

#[test]
fn a_replay_against_a_reloaded_state_decides_nothing_new() {
    // 回放重新注入它记录下的那些被接受决定；它绝不能向模型要
    // 新的决定。会话自己的计数器就是证人：它们不动。
    let fixture = Fixture::new("replay-counters");
    let mut session = fixture.session();
    session.start().expect("start the session");
    session.advance(3).expect("advance three ticks");
    let accepted = session.proposals_applied();
    let rejected = session.proposals_rejected();
    let expired = session.proposals_expired();

    session
        .replay_to(Tick::new(WORLD_TICK + 1))
        .expect("the recorded trace replays");

    assert_eq!(session.proposals_applied(), accepted);
    assert_eq!(session.proposals_rejected(), rejected);
    assert_eq!(session.proposals_expired(), expired);
}
