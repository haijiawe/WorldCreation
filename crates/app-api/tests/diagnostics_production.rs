//! Production counter proofs (JOB-0030 §6.1).
//!
//! 这些测试的要点是结构性测试无法给出的那一个：在一次经公开入口的真实调用
//! 之后，用户在诊断面板里看到的计数器不再是
//! longer zero. Every assertion here is a *delta* measured around one real call — a
//! projection query, a world open, an export, an import, a narrative read, a world list —
//! so a `record()` that silently became a no-op turns these red instead of leaving a green
//! 只钉住结构体形状的那种测试。
//!
//! # 为什么只用一个互斥锁
//!
//! 计数器是进程级的 `AtomicU64`，而 `cargo test` 会在多个线程上运行同一个
//! 二进制里的测试。两个测试围绕同一个计数器读「之前」与「之后」
//! 就会竞争。[`SERIAL`] 让每个测量增量的测试成为本文件中
//! 唯一这样做的那一个；代价远不到一秒的串行化。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use app_api::diagnostics::{
    DiagnosticsOp, Metric, enabled, global_metrics, global_operations, recent_errors, set_enabled,
};
use app_api::projection::{
    ProjectionRequest, WorldCatalog, WorldSummary, list_worlds,
    projection_query_with_correlation_id,
};
use app_api::workspace::Workspace;
use app_api::{export_world, import_world, narrative_batch};
use world_domain::{Revision, Tick, WorldId};
use world_sim::{WorldSession, default_registry, state::WorldState};
use world_store::{NarrativeStore, SqliteSaveSink, WorldPaths};

/// 串行化本文件中的增量测量；见模块文档。
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn op(op: DiagnosticsOp) -> u64 {
    global_operations().get(op)
}

fn counter(metric: Metric) -> u64 {
    global_metrics().get(metric)
}

fn world_id(byte: u8) -> WorldId {
    WorldId::from_bytes([byte; 16])
}

fn world_state(id: WorldId, tick: u64, revision: u64) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_id = id;
    state.meta.name = "诊断测试世界".to_owned();
    state.meta.tick = Tick::new(tick);
    state.meta.revision = Revision::new(revision);
    state
}

fn request(world_hex: &str, view: &str) -> ProjectionRequest {
    ProjectionRequest {
        world_id: world_hex.to_owned(),
        view: view.to_owned(),
        cursor: None,
        limit: None,
    }
}

/// 一个唯一的临时目录，会自行删除。
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "app-api-diagnostics-production-{label}-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create scratch directory");
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }

    fn join(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// 按 Studio 的方式创建世界：一个全新的世界目录，一份已提交的存档。
fn seed_world(data_dir: &Path, id: WorldId, name: &str, tick: u64, revision: u64) {
    let paths = WorldPaths::under_data_dir(data_dir, &id.to_hex());
    paths.create_save_dirs().expect("create world directories");
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("open save index");

    let mut world = WorldState::default();
    world.meta.world_id = id;
    world.meta.name = name.to_owned();
    world.meta.tick = Tick::new(tick);
    world.meta.revision = Revision::new(revision);

    let registry = default_registry().expect("build system registry");
    let mut session = WorldSession::new(world, registry, sink);
    session.save().expect("commit the seed save");
}

/// 背后没有任何存储的目录：`list_worlds` 只做校验与排序，因此一个
/// 空的假实现就是对真实函数的一次真实调用。
struct FakeCatalog {
    worlds: Vec<WorldSummary>,
}

impl WorldCatalog for FakeCatalog {
    fn worlds(&self) -> Vec<WorldSummary> {
        self.worlds.clone()
    }
}

#[test]
fn the_default_switch_is_on_when_nothing_turned_it_off() {
    // Runs in its own process (one integration-test binary), and nothing in this file
    // 先关闭开关再恢复它，因此默认值在这里可观察。
    // crate 内的单元测试无法断言这一点：它们与一个会翻转开关的测试共享同一个进程。
    let _guard = serial();
    assert!(enabled(), "diagnostics.enabled defaults to on");
}

#[test]
fn a_projection_query_moves_both_projection_counters() {
    let _guard = serial();
    let id = world_id(0x31);
    let state = world_state(id, 12, 3);
    let pages_before = counter(Metric::ProjectionPages);
    let attempts_before = op(DiagnosticsOp::ProjectionQuery);

    let page = projection_query_with_correlation_id(
        &state,
        &request(&id.to_hex(), "being_list"),
        "diag-prod-projection",
    )
    .expect("an empty world still yields an empty first page");
    assert_eq!(page.world_id, id.to_hex());

    assert_eq!(
        counter(Metric::ProjectionPages),
        pages_before + 1,
        "a served page must move projection.pages"
    );
    assert_eq!(
        op(DiagnosticsOp::ProjectionQuery),
        attempts_before + 1,
        "a served page must move projection.query"
    );
}

#[test]
fn a_refused_projection_query_counts_an_attempt_but_no_page() {
    let _guard = serial();
    let id = world_id(0x32);
    let state = world_state(id, 4, 1);
    let pages_before = counter(Metric::ProjectionPages);
    let attempts_before = op(DiagnosticsOp::ProjectionQuery);

    let error = projection_query_with_correlation_id(
        &state,
        &request(&id.to_hex(), "not_a_view"),
        "diag-prod-refused",
    )
    .expect_err("an unknown view is refused");
    assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");

    assert_eq!(
        op(DiagnosticsOp::ProjectionQuery),
        attempts_before + 1,
        "a refusal is still an attempt, because that is what support needs to see"
    );
    assert_eq!(
        counter(Metric::ProjectionPages),
        pages_before,
        "no page was served, so projection.pages must not move"
    );

    let ring = recent_errors();
    assert!(
        ring.iter()
            .any(|row| row.correlation_id == "diag-prod-refused"
                && row.source == "projection_query"
                && row.code == "INVALID_ARGUMENT"),
        "the refusal must be in the ring with its own correlation id, got {ring:?}"
    );
}

#[test]
fn a_narrative_query_moves_the_narrative_counter() {
    let _guard = serial();
    let id = world_id(0x33);
    let store = NarrativeStore::open_in_memory().expect("open an in-memory narrative store");
    let before = op(DiagnosticsOp::NarrativeQuery);

    let batch = narrative_batch(id, None, None, Some(&store), "diag-prod-narrative")
        .expect("an empty side channel is an empty page, not a failure");
    assert_eq!(batch.world_id, id.to_hex());

    assert_eq!(op(DiagnosticsOp::NarrativeQuery), before + 1);
}

#[test]
fn a_world_open_moves_the_world_open_counter() {
    let _guard = serial();
    let id = world_id(0x34);
    let scratch = Scratch::new("open");
    seed_world(scratch.path(), id, "Open Me", 90, 5);

    let before = op(DiagnosticsOp::WorldOpen);
    let mut workspace = Workspace::new();
    workspace
        .projection_query(
            scratch.path(),
            &request(&id.to_hex(), "world_overview"),
            "diag-prod-open",
        )
        .expect("the seeded world opens through the workspace");

    assert_eq!(
        op(DiagnosticsOp::WorldOpen),
        before + 1,
        "opening a world through the workspace must move world.open"
    );
}

#[test]
fn export_and_import_move_their_counters() {
    let _guard = serial();
    let id = world_id(0x35);
    let scratch = Scratch::new("export");
    let destination = scratch.join("world.wcexport");
    seed_world(scratch.path(), id, "Export Me", 300, 9);

    let export_before = op(DiagnosticsOp::WorldExport);
    export_world(
        scratch.path(),
        &destination,
        &id.to_hex(),
        "0.1.0",
        "diag-prod-export",
    )
    .expect("the seeded world exports");
    assert_eq!(op(DiagnosticsOp::WorldExport), export_before + 1);

    // 导入到第二个空的数据目录：用户交过来的正是同一份产物。
    let target = Scratch::new("import");
    let import_before = op(DiagnosticsOp::WorldImport);
    import_world(target.path(), &destination, "diag-prod-import")
        .expect("the artifact imports into an empty data directory");
    assert_eq!(op(DiagnosticsOp::WorldImport), import_before + 1);
}

#[test]
fn a_list_worlds_call_moves_the_list_counter() {
    let _guard = serial();
    let before = op(DiagnosticsOp::WorldList);
    let worlds = list_worlds(&FakeCatalog { worlds: Vec::new() }).expect("an empty catalog lists");
    assert!(worlds.is_empty());
    assert_eq!(op(DiagnosticsOp::WorldList), before + 1);
}

/// §6.1 的核心证明：一次真实会话经每个公开入口走过，会让
/// every lifecycle counter non-zero. Mutation (c) — making `record_op` a no-op — turns
/// 这个测试变红，而它存在的全部意义就在于此。
#[test]
fn every_lifecycle_counter_is_non_zero_after_one_real_session() {
    let _guard = serial();
    let id = world_id(0x36);
    let scratch = Scratch::new("session");
    seed_world(scratch.path(), id, "Session World", 500, 12);
    let destination = scratch.join("session.wcexport");

    let empty_state = world_state(id, 500, 12);
    let _ = list_worlds(&FakeCatalog { worlds: Vec::new() }).expect("list");
    let _ = projection_query_with_correlation_id(
        &empty_state,
        &request(&id.to_hex(), "being_list"),
        "diag-prod-session-projection",
    )
    .expect("projection");
    let mut workspace = Workspace::new();
    workspace
        .projection_query(
            scratch.path(),
            &request(&id.to_hex(), "world_overview"),
            "diag-prod-session-open",
        )
        .expect("open");
    let store = NarrativeStore::open_in_memory().expect("narrative store");
    let _ = narrative_batch(id, None, None, Some(&store), "diag-prod-session-narrative")
        .expect("narrative");
    export_world(
        scratch.path(),
        &destination,
        &id.to_hex(),
        "0.1.0",
        "diag-prod-session-export",
    )
    .expect("export");
    let target = Scratch::new("session-import");
    import_world(target.path(), &destination, "diag-prod-session-import").expect("import");

    for operation in DiagnosticsOp::ALL {
        assert!(
            op(operation) > 0,
            "{} is still zero after a full session; the counting seam is not wired",
            operation.name()
        );
    }
    assert!(
        counter(Metric::ProjectionPages) > 0,
        "the §4.4 projection.pages counter is still zero after a served page"
    );
}

/// 这个开关区分「面板是空的」与「应用没在计数」：
/// 关掉它计数器必须冻结，再打开它们必须移动。
#[test]
fn a_disabled_switch_freezes_the_counters() {
    let _guard = serial();
    let id = world_id(0x37);
    let state = world_state(id, 7, 2);
    let request = request(&id.to_hex(), "being_list");

    let previous = set_enabled(false);
    assert!(previous, "the switch was on before this test turned it off");
    assert!(!enabled());

    let attempts_before = op(DiagnosticsOp::ProjectionQuery);
    let pages_before = counter(Metric::ProjectionPages);
    projection_query_with_correlation_id(&state, &request, "diag-prod-off")
        .expect("the query itself still works with diagnostics off");
    assert_eq!(
        op(DiagnosticsOp::ProjectionQuery),
        attempts_before,
        "a disabled switch must make record_op a no-op"
    );
    assert_eq!(
        counter(Metric::ProjectionPages),
        pages_before,
        "a disabled switch must make record a no-op"
    );

    let was_off = set_enabled(true);
    assert!(!was_off, "set_enabled returns the previous value");
    projection_query_with_correlation_id(&state, &request, "diag-prod-on")
        .expect("the query works with diagnostics on");
    assert_eq!(op(DiagnosticsOp::ProjectionQuery), attempts_before + 1);
}
