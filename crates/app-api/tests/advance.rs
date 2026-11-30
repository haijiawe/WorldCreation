//! `advance_world`：推动世界时钟的宿主命令。
//!
//! 这里每个测试都经 [`Workspace::advance_world`] 进入，也就是 Tauri 命令所调用的同一个方法，
//! 而不是直接经 [`app_api::advance::advance_requested`]。这是刻意的：
//! what needs pinning is the *command*, and the command's promises are about things a unit test on
//! 裸会话看不到这些——被拒绝的请求没有打开任何东西、UI 之后读到
//! 的投影就是那个被推进的世界，以及 tick 之后的存档确实
//! 落到了磁盘上。
//!
//! The world is seeded small (two beings) on purpose: these are contract tests, not benchmarks,
//! 而命令内部的截止时间以数十秒计。

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use app_api::advance::{
    ADVANCE_MAX_TICKS, REASON_ADVANCE_NOTHING_TO_DO, REASON_ADVANCE_TOO_MANY_TICKS,
};
use app_api::projection::{ProjectionRequest, ProjectionRow};
use app_api::workspace::Workspace;
use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Revision, Tick, WorldId};
use world_sim::state::{Being, Location, Region, WorldState};
use world_sim::{WorldSession, default_registry};
use world_store::{SqliteSaveSink, WorldPaths};

const WORLD_BYTE: u8 = 0x5b;

fn world_id() -> WorldId {
    WorldId::from_bytes([WORLD_BYTE; 16])
}

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("fixture entity ids are valid")
}

/// A world with one region, one place with food, and two beings: enough for a tick to run, small
/// 足够快，让一千次仍然是一场测试而不是一次等待。
fn world_state() -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_id = world_id();
    state.meta.name = "Advance Basin".to_string();
    state.meta.tick = Tick::new(0);
    state.meta.revision = Revision::new(1);

    let region = entity(EntityKind::Region, 1);
    state.physical.regions.insert(
        region,
        Region {
            id: region,
            name: "Lowlands".to_string(),
            climate_code: 3,
            food_capacity: Grams::new(1_000_000),
            x: 0,
            y: 0,
        },
    );
    let at = entity(EntityKind::Location, 1);
    state.physical.locations.insert(
        at,
        Location {
            id: at,
            region,
            name: "Greywater Mill".to_string(),
            food_stock: Grams::new(500_000),
            food_capacity: Grams::new(1_000_000),
            regen_per_tick: Grams::new(10),
        },
    );
    for counter in 1..=2u128 {
        let id = entity(EntityKind::Being, counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("B{counter}"),
                location: at,
                hunger: BasisPoints::new(200),
                energy: BasisPoints::new(800),
                alive: true,
            },
        );
    }
    state
}

struct TempDataDir {
    path: PathBuf,
}

impl TempDataDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "app-api-advance-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("create the temporary data dir");
        Self { path }
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempDataDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// 提交一份夹具世界的新存档，好让工作区可以从目录里打开它。
fn seeded(label: &str) -> TempDataDir {
    let dir = TempDataDir::new(label);
    let paths = WorldPaths::under_data_dir(dir.path(), &world_id().to_hex());
    let sink =
        SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("open a fresh save index");
    let registry = default_registry().expect("build the default registry");
    let mut session = WorldSession::new(world_state(), registry, sink);
    session.save().expect("commit the seed save");
    dir
}

fn overview_request() -> ProjectionRequest {
    ProjectionRequest {
        world_id: world_id().to_hex(),
        view: "world_overview".to_string(),
        cursor: None,
        limit: None,
    }
}

/// `world_overview` 页面报告的 tick，也就是 Studio 展示的那个。
fn projected_tick(workspace: &mut Workspace, dir: &std::path::Path) -> String {
    let answer = workspace
        .projection_query(dir, &overview_request(), "corr-read")
        .expect("the world projects after an advance");
    match answer.page.rows.as_slice() {
        [ProjectionRow::WorldOverview(row)] => row.tick.clone(),
        other => panic!("world_overview must return exactly one row, got {other:?}"),
    }
}

#[test]
fn advancing_five_ticks_moves_the_world_exactly_five() {
    let dir = seeded("five");
    let hex = world_id().to_hex();
    let mut workspace = Workspace::new();

    let answer = workspace
        .advance_world(dir.path(), Some(&hex), 5, "corr-1")
        .expect("five ticks are a legal request");

    assert_eq!(answer.report.world_id, hex, "the report names the world");
    assert_eq!(
        answer.report.from_tick, "0",
        "the seed world starts at tick 0"
    );
    assert_eq!(
        answer.report.to_tick, "5",
        "the report states where the world now stands"
    );
    assert_eq!(
        projected_tick(&mut workspace, dir.path()),
        "5",
        "the projection the UI reads agrees with the report"
    );
}

#[test]
fn two_advances_are_continuous_and_the_second_reuses_the_open_world() {
    let dir = seeded("continuity");
    let hex = world_id().to_hex();
    let mut workspace = Workspace::new();

    let first = workspace
        .advance_world(dir.path(), Some(&hex), 3, "corr-1")
        .expect("three ticks");
    assert_eq!(first.report.to_tick, "3");

    // 世界打开之后 Studio 发的是 `None`：命令必须推进它
    // 已经持有的那个世界，而不是拒绝或另开一个。
    let second = workspace
        .advance_world(dir.path(), None, 7, "corr-2")
        .expect("seven more ticks on the open world");

    assert_eq!(
        second.report.from_tick, "3",
        "the second call starts where the first stopped"
    );
    assert_eq!(
        second.report.to_tick, "10",
        "3 + 7 ticks is tick 10, with no tick skipped between calls"
    );
    assert_eq!(projected_tick(&mut workspace, dir.path()), "10");
}

#[test]
fn too_many_ticks_is_refused_and_the_world_does_not_move() {
    let dir = seeded("refused");
    let hex = world_id().to_hex();
    let mut workspace = Workspace::new();

    let error = workspace
        .advance_world(dir.path(), Some(&hex), ADVANCE_MAX_TICKS + 1, "corr-1")
        .expect_err("more than the cap must be refused");

    assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
    let details = error.details.expect("the refusal carries its reason");
    assert_eq!(details["reason"], REASON_ADVANCE_TOO_MANY_TICKS);
    assert_eq!(details["max_ticks"], ADVANCE_MAX_TICKS);
    assert_eq!(details["requested_ticks"], ADVANCE_MAX_TICKS + 1);

    // 这次拒绝不得推进任何东西。投影证明世界仍停在
    // 种子写入的那个 tick：一次先跑了几个 tick 的「失败」推进会在这里暴露。
    assert_eq!(
        projected_tick(&mut workspace, dir.path()),
        "0",
        "a refused advance must leave the world exactly where it was"
    );

    // 而命令之后仍然可用，从拒绝所没有触碰的那个 tick 继续。
    let next = workspace
        .advance_world(dir.path(), Some(&hex), 1, "corr-2")
        .expect("one tick is legal");
    assert_eq!(next.report.from_tick, "0");
    assert_eq!(next.report.to_tick, "1");
}

#[test]
fn zero_ticks_is_refused_with_its_own_reason() {
    let dir = seeded("zero");
    let hex = world_id().to_hex();
    let mut workspace = Workspace::new();

    let error = workspace
        .advance_world(dir.path(), Some(&hex), 0, "corr-1")
        .expect_err("zero ticks cannot advance anything");

    assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
    assert_eq!(
        error.details.expect("the refusal carries its reason")["reason"],
        REASON_ADVANCE_NOTHING_TO_DO
    );
    assert_eq!(projected_tick(&mut workspace, dir.path()), "0");
}

#[test]
fn the_cap_itself_is_accepted() {
    let dir = seeded("cap");
    let hex = world_id().to_hex();
    let mut workspace = Workspace::new();

    let answer = workspace
        .advance_world(dir.path(), Some(&hex), ADVANCE_MAX_TICKS, "corr-1")
        .expect("the cap is a legal request, not the first illegal one");

    assert_eq!(answer.report.from_tick, "0");
    assert_eq!(answer.report.to_tick, ADVANCE_MAX_TICKS.to_string());
}

#[test]
fn the_same_advance_from_the_same_save_reaches_the_same_hash() {
    // 两个各自持有同一份种子世界的独立数据目录：同一条命令必须到达
    // same tick *and* the same state hash. That is the determinism claim the kernel makes, checked
    // 经由用户唯一驱动的那个入口。
    let left = seeded("hash-a");
    let right = seeded("hash-b");
    let hex = world_id().to_hex();

    let mut left_workspace = Workspace::new();
    let mut right_workspace = Workspace::new();

    let this = left_workspace
        .advance_world(left.path(), Some(&hex), 4, "corr-a")
        .expect("four ticks on the first copy");
    let that = right_workspace
        .advance_world(right.path(), Some(&hex), 4, "corr-b")
        .expect("four ticks on the second copy");

    assert_eq!(this.report.to_tick, that.report.to_tick);
    assert_eq!(
        this.report.state_hash, that.report.state_hash,
        "the same save plus the same ticks must produce the same state hash"
    );
    assert_eq!(
        this.report.state_hash.len(),
        64,
        "the hash is 32 bytes of lowercase hex"
    );
}

#[test]
fn the_advance_is_saved_so_a_reopened_world_starts_at_the_new_tick() {
    let dir = seeded("durable");
    let hex = world_id().to_hex();
    let mut workspace = Workspace::new();

    workspace
        .advance_world(dir.path(), Some(&hex), 6, "corr-1")
        .expect("six ticks");

    // 像关闭应用那样丢弃会话，然后从磁盘把世界读回来：
    // 报告不得声称存档并未持久化的进展。
    workspace.stop();

    let paths = WorldPaths::under_data_dir(dir.path(), &hex);
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots())
        .expect("reopen the save index after the advance");
    let registry = default_registry().expect("build the default registry");
    let session = WorldSession::open(world_id(), registry, sink).expect("load the saved world");

    assert_eq!(
        session.tick(),
        Tick::new(6),
        "the ticks are durable: the last save holds the advanced world"
    );
}

#[test]
fn an_unnamed_world_with_nothing_open_is_refused() {
    // 世界打开之后 Studio 发 `world_id: null`；在那之前它是空选择，
    // 而命令必须如实说明，而不是随便挑一个世界。
    let dir = seeded("unnamed");
    let mut workspace = Workspace::new();

    let error = workspace
        .advance_world(dir.path(), None, 1, "corr-1")
        .expect_err("no world is open and the request named none");

    assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
}
