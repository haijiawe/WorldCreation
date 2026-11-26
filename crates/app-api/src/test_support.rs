//! Fixtures for the app-api crate's tests.
//!
//! The catalog and projection workspace are about *real* files: a save index on disk, a
//! snapshot behind it, the session that decodes them. A fixture that stubbed those out
//! would test a different program, so these helpers write genuine worlds through the
//! documented seams and let the code under test read them back.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use world_domain::{Revision, Tick, WorldId};
use world_sim::{WorldSession, WorldState};
use world_store::SqliteSaveSink;

use crate::catalog::world_paths;

/// A temporary app data directory that deletes itself.
///
/// Named after the test so a failure that leaves a directory behind is traceable, and
/// suffixed with the pid + a counter so parallel test binaries never collide.
#[derive(Debug)]
pub struct TempDataDir {
    path: PathBuf,
}

impl TempDataDir {
    /// Creates an empty data directory for `label`.
    pub fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = format!(
            "app-api-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("create the temporary data dir");
        Self { path }
    }

    /// The data directory the host would be given.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDataDir {
    fn drop(&mut self) {
        // Best effort: a leaked temp dir must not fail the test that just passed.
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Writes one world with a single committed save.
///
/// This goes through `WorldSession::new` + `save`, i.e. the same path the product uses, so
/// the resulting index/snapshot pair is what a real world looks like on disk.
pub fn seed_world(
    data_dir: &Path,
    world_id: WorldId,
    name: &str,
    tick: u64,
    revision: u64,
) -> PathBuf {
    seed_world_with(data_dir, world_id, name, tick, revision, |_| {})
}

/// Writes one world with a single committed save, letting the caller populate the state.
///
/// `populate` runs before the save is committed, so whatever it adds is in the snapshot a
/// production reader sees. It exists because `WorldState::default()` has no inhabitants:
/// anything that has to find a *being* needs a fixture, and a fixture must go through the
/// same save path as a real world or the test would prove something about a different
/// program.
pub fn seed_world_with(
    data_dir: &Path,
    world_id: WorldId,
    name: &str,
    tick: u64,
    revision: u64,
    populate: impl FnOnce(&mut WorldState),
) -> PathBuf {
    let paths = world_paths(data_dir, world_id);
    let sink =
        SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("open a fresh save index");

    let mut world = WorldState::default();
    world.meta.world_id = world_id;
    world.meta.name = name.to_string();
    world.meta.tick = Tick::new(tick);
    world.meta.revision = Revision::new(revision);
    populate(&mut world);

    let registry = world_sim::default_registry().expect("build the default registry");
    let mut session = WorldSession::new(world, registry, sink);
    session.save().expect("commit the seed save");

    world_paths(data_dir, world_id).index()
}

/// Loads one world's latest save as a live session, for tests that need the state itself.
pub fn load_world(data_dir: &Path, world_id: WorldId) -> WorldSession<SqliteSaveSink> {
    let paths = world_paths(data_dir, world_id);
    let sink = SqliteSaveSink::open(&paths.index(), &paths.snapshots())
        .expect("open the seeded save index");
    let registry = world_sim::default_registry().expect("build the default registry");
    WorldSession::open(world_id, registry, sink).expect("reopen the seeded world")
}
