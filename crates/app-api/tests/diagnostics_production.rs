//! Production counter proofs (JOB-0030 §6.1).
//!
//! The point of these tests is the one a structural test cannot make: after a real call
//! through a public entry point, the counter a user sees in the diagnostics panel is no
//! longer zero. Every assertion here is a *delta* measured around one real call — a
//! projection query, a world open, an export, an import, a narrative read, a world list —
//! so a `record()` that silently became a no-op turns these red instead of leaving a green
//! test that only pins the shape of a struct.
//!
//! # Why one mutex
//!
//! The counters are process-wide `AtomicU64`s, and `cargo test` runs the tests in one
//! binary on several threads. Two tests reading "before" and "after" around the same
//! counter would race. [`SERIAL`] makes each test that measures a delta the only test in
//! this file doing so; the cost is well under a second of serialisation.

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

/// Serialises the delta measurements in this file; see the module docs.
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

/// A unique scratch directory that deletes itself.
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

/// Creates a world the way the studio does: a fresh world directory, one committed save.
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

/// A catalog with no storage behind it: `list_worlds` only validates and sorts, so an
/// empty fake is a real call to the real function.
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
    // disables the switch before restoring it, so the default is observable here. The
    // in-crate unit tests cannot assert this: they share a process with a test that flips it.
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

    // Import into a second, empty data directory: the same artifact a user would hand over.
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

/// The headline proof of §6.1: one real session through every public entry point leaves
/// every lifecycle counter non-zero. Mutation (c) — making `record_op` a no-op — turns
/// this test red, which is the whole point of it existing.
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

/// The switch is the difference between "the panel is empty" and "the app is not counting":
/// with it off the counters must freeze, and with it on again they must move.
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
