//! The save-index world catalog: one data directory read as §5.3 world summaries.
//!
//! `app-api` owns the contract ([`WorldSummary`], [`WorldCatalog`]), so it also owns the
//! adapter that fills it: turning the save index that `world-store` keeps into the
//! summaries the UI lists. The Tauri host is left with command plumbing only — it names
//! the data directory, calls [`SaveIndexCatalog::open`] and hands the catalog to
//! [`crate::list_worlds`]. The on-disk layout — one directory per world under the app data
//! root, each holding its save index and the snapshot directory that index resolves
//! against — belongs to `world-store`: this module asks [`world_store::WorldPaths`] for
//! the paths and never spells them itself.
//!
//! One world per entry in the index root. Each summary comes from the world's *latest*
//! save, decoded through the documented seams (`world_store::SqliteSaveSink` for the index,
//! `world_sim::WorldSession` for the state), so the catalog reports the world's real name,
//! tick and revision rather than whatever a file name happens to say.
//!
//! Nothing here may skip a record: §5.3 rule 11 makes "a world is missing from the list" a
//! bug the user cannot report, so a directory that is not a world id, a world without an
//! index, a corrupt index and a snapshot that will not decode all become `INTERNAL` with
//! the offending path named.

use std::path::{Path, PathBuf};

use world_domain::WorldId;
use world_sim::WorldSession;
use world_store::{SqliteSaveSink, WORLDS_DIR, WorldPaths};

use crate::error::ApiError;
use crate::projection::{WorldCatalog, WorldSummary};

/// `<data_dir>/worlds`: the root the catalog enumerates.
pub(crate) fn worlds_root(data_dir: &Path) -> PathBuf {
    data_dir.join(WORLDS_DIR)
}

/// `<data_dir>/worlds/<world_id>`: the paths one world owns on disk (§9.1).
///
/// The directory name is the lowercase hex form of the id — the same form §5.3 puts on the
/// wire — so a world's directory and its `world_id` are the same string. Which file and
/// which subdirectories live inside it is `world-store`'s business, not the caller's.
pub(crate) fn world_paths(data_dir: &Path, world_id: WorldId) -> WorldPaths {
    WorldPaths::under_data_dir(data_dir, &world_id.to_hex())
}

/// The save index of every world under one data directory, already validated.
///
/// Construction is the fallible half ([`SaveIndexCatalog::open`]); the [`WorldCatalog`]
/// trait it implements is infallible by contract, so by the time [`crate::list_worlds`]
/// sees it there is nothing left that can fail. `app-api` still re-validates and sorts —
/// that is the contract check, not duplicated work being trusted.
#[derive(Debug, Clone)]
pub struct SaveIndexCatalog {
    worlds: Vec<WorldSummary>,
}

impl SaveIndexCatalog {
    /// Enumerates the index root and decodes one summary per world.
    ///
    /// A missing index root means "this profile has no worlds yet" and yields an empty
    /// catalog; every other failure is `INTERNAL`.
    ///
    /// # Errors
    ///
    /// [`ApiError`] with [`crate::ErrorCode::Internal`] when the index root cannot be
    /// read, an entry is not a world id, a world has no save index, the index will not
    /// open, the world has no save, or the latest snapshot cannot be decoded.
    pub fn open(data_dir: impl AsRef<Path>, correlation_id: &str) -> Result<Self, ApiError> {
        let worlds = scan(data_dir.as_ref(), correlation_id)?;
        Ok(Self { worlds })
    }
}

impl WorldCatalog for SaveIndexCatalog {
    fn worlds(&self) -> Vec<WorldSummary> {
        self.worlds.clone()
    }
}

/// Reads the index root and returns one summary per world directory.
fn scan(data_dir: &Path, correlation_id: &str) -> Result<Vec<WorldSummary>, ApiError> {
    let root = worlds_root(data_dir);
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        // No worlds yet is a valid state, not a broken one.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(ApiError::internal(
                format!(
                    "cannot read the world index root {}: {error}",
                    root.display()
                ),
                correlation_id,
            ));
        }
    };

    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| {
            ApiError::internal(
                format!(
                    "cannot read an entry of the world index root {}: {error}",
                    root.display()
                ),
                correlation_id,
            )
        })?;
        names.push(entry.file_name());
    }
    // Deterministic order, so a corrupt catalog always blames the same first record.
    names.sort();

    let mut worlds = Vec::with_capacity(names.len());
    for name in names {
        let name = name.to_string_lossy().into_owned();
        let world_id = WorldId::from_hex(&name).map_err(|source| {
            ApiError::internal(
                format!(
                    "world index entry {name:?} in {} is not a world id: {source}",
                    root.display()
                ),
                correlation_id,
            )
        })?;
        worlds.push(load_summary(data_dir, world_id, correlation_id)?);
    }
    Ok(worlds)
}

/// Decodes one world's latest save into the §5.3 summary the UI lists.
fn load_summary(
    data_dir: &Path,
    world_id: WorldId,
    correlation_id: &str,
) -> Result<WorldSummary, ApiError> {
    let hex = world_id.to_hex();
    let index = world_paths(data_dir, world_id).index();
    if !index.is_file() {
        return Err(ApiError::internal(
            format!(
                "world {hex} has no save index at {}; the directory is a catalog record but \
                 nothing can be read from it",
                index.display()
            ),
            correlation_id,
        ));
    }

    let session = open_world_session(data_dir, world_id, correlation_id)?;
    let world = session.world();

    // The index record and the snapshot it points at must agree. If they do not, the pair
    // was assembled by something other than the save protocol and the tick shown in the UI
    // would be a guess, so it is reported instead of rendered.
    if let Some(record) = session.last_save()
        && (record.tick != world.meta.tick || record.revision != world.meta.revision)
    {
        return Err(ApiError::internal(
            format!(
                "world {hex} disagrees with its own save index: index records tick={} revision={}, \
                 snapshot holds tick={} revision={}",
                record.tick, record.revision, world.meta.tick, world.meta.revision
            ),
            correlation_id,
        ));
    }

    Ok(WorldSummary {
        world_id: hex,
        name: world.meta.name.clone(),
        tick: world.meta.tick.to_string(),
        revision: world.meta.revision.to_string(),
    })
}

/// Opens the save index of one world.
///
/// # Errors
///
/// [`ApiError`] with [`crate::ErrorCode::Internal`] when the index file cannot be opened
/// (corrupt database, unusable directory, unsupported index schema).
pub(crate) fn open_sink(
    data_dir: &Path,
    world_id: WorldId,
    correlation_id: &str,
) -> Result<SqliteSaveSink, ApiError> {
    let paths = world_paths(data_dir, world_id);
    let db_path = paths.index();
    let snapshots = paths.snapshots();
    SqliteSaveSink::open(&db_path, &snapshots).map_err(|source| {
        ApiError::internal(
            format!(
                "cannot open the save index {} for world {}: {source}",
                db_path.display(),
                world_id.to_hex()
            ),
            correlation_id,
        )
    })
}

/// Loads one world's latest save as a live session.
///
/// The caller owns the returned session; nothing here caches it (the projection workspace
/// keeps at most one open, see [`crate::workspace`]).
///
/// # Errors
///
/// [`ApiError`] with [`crate::ErrorCode::Internal`] when the registry cannot be built, the
/// index cannot be opened, the world has no save, the snapshot does not decode, or the
/// snapshot turns out to hold a different world than its directory.
pub(crate) fn open_world_session(
    data_dir: &Path,
    world_id: WorldId,
    correlation_id: &str,
) -> Result<WorldSession<SqliteSaveSink>, ApiError> {
    let hex = world_id.to_hex();
    let sink = open_sink(data_dir, world_id, correlation_id)?;
    let registry = world_sim::default_registry().map_err(|source| {
        ApiError::internal(
            format!("cannot build the system registry for world {hex}: {source}"),
            correlation_id,
        )
    })?;
    let session = WorldSession::open(world_id, registry, sink).map_err(|source| {
        ApiError::internal(
            format!(
                "cannot load world {hex} from {}: {source}",
                world_paths(data_dir, world_id).root().display()
            ),
            correlation_id,
        )
    })?;

    let held = session.world().meta.world_id;
    if held != world_id {
        return Err(ApiError::internal(
            format!(
                "world directory {} holds world {} instead of {hex}",
                world_paths(data_dir, world_id).root().display(),
                held.to_hex()
            ),
            correlation_id,
        ));
    }
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempDataDir, seed_world};

    fn world(byte: u8) -> WorldId {
        WorldId::from_bytes([byte; 16])
    }

    #[test]
    fn empty_index_root_lists_no_worlds() {
        let data_dir = TempDataDir::new("catalog-empty");

        // The root does not exist yet: a fresh profile, not a failure.
        let catalog = SaveIndexCatalog::open(data_dir.path(), "corr-empty").expect("empty catalog");
        assert!(catalog.worlds().is_empty());

        // An existing but empty root behaves the same way.
        std::fs::create_dir_all(worlds_root(data_dir.path())).expect("create index root");
        let catalog = SaveIndexCatalog::open(data_dir.path(), "corr-empty").expect("empty catalog");
        assert!(catalog.worlds().is_empty());
        assert!(
            crate::list_worlds(&catalog)
                .expect("valid catalog")
                .is_empty()
        );
    }

    #[test]
    fn one_world_is_listed_with_its_decoded_name_and_clock() {
        let data_dir = TempDataDir::new("catalog-one");
        let world_id = world(0x11);
        seed_world(data_dir.path(), world_id, "Verdant Reach", 42, 7);

        let catalog = SaveIndexCatalog::open(data_dir.path(), "corr-one").expect("catalog");
        assert_eq!(
            catalog.worlds(),
            vec![WorldSummary {
                world_id: world_id.to_hex(),
                name: "Verdant Reach".to_string(),
                tick: "42".to_string(),
                revision: "7".to_string(),
            }]
        );

        // The same records survive `app-api`'s validation, sorted and unchanged.
        let listed = crate::list_worlds(&catalog).expect("contract-valid records");
        assert_eq!(listed, catalog.worlds());
    }

    #[test]
    fn every_world_in_the_index_is_listed_once_sorted_by_world_id() {
        let data_dir = TempDataDir::new("catalog-two");
        let low = world(0x01);
        let high = world(0xfe);
        seed_world(data_dir.path(), high, "Later", 3, 1);
        seed_world(data_dir.path(), low, "Earlier", 9, 2);

        let catalog = SaveIndexCatalog::open(data_dir.path(), "corr-two").expect("catalog");
        let listed = crate::list_worlds(&catalog).expect("contract-valid records");

        assert_eq!(listed.len(), 2, "a missing world is a bug, not a skip");
        assert_eq!(listed[0].world_id, low.to_hex());
        assert_eq!(listed[1].world_id, high.to_hex());
        assert_eq!(listed[0].name, "Earlier");
        assert_eq!(listed[0].tick, "9");
    }

    #[test]
    fn corrupt_index_record_is_internal() {
        let data_dir = TempDataDir::new("catalog-corrupt");
        let world_id = world(0x33);
        let index = world_paths(data_dir.path(), world_id).index();
        std::fs::create_dir_all(index.parent().expect("world dir")).expect("create world dir");
        std::fs::write(&index, b"this is not a sqlite database").expect("write garbage index");

        let error = SaveIndexCatalog::open(data_dir.path(), "corr-corrupt")
            .expect_err("a corrupt index must not be skipped");

        assert_eq!(error.code.as_str(), "INTERNAL");
        assert_eq!(error.correlation_id, "corr-corrupt");
        assert!(
            error.message.contains(&world_id.to_hex()),
            "message must name the world: {}",
            error.message
        );
    }

    #[test]
    fn directory_that_is_not_a_world_id_is_internal() {
        let data_dir = TempDataDir::new("catalog-bad-name");
        let bogus = worlds_root(data_dir.path()).join("not-a-world");
        std::fs::create_dir_all(&bogus).expect("create bogus entry");

        let error = SaveIndexCatalog::open(data_dir.path(), "corr-name")
            .expect_err("an unknown directory must not be skipped");
        assert_eq!(error.code.as_str(), "INTERNAL");
        assert!(
            error.message.contains("not-a-world"),
            "message: {}",
            error.message
        );
    }

    #[test]
    fn world_without_a_save_index_is_internal() {
        let data_dir = TempDataDir::new("catalog-no-index");
        let world_id = world(0x44);
        std::fs::create_dir_all(world_paths(data_dir.path(), world_id).root())
            .expect("create world dir");

        let error = SaveIndexCatalog::open(data_dir.path(), "corr-no-index")
            .expect_err("a world with no index must not be listed");
        assert_eq!(error.code.as_str(), "INTERNAL");
        assert!(
            error.message.contains(world_store::WORLD_INDEX_FILE),
            "message must name the missing file: {}",
            error.message
        );
    }

    #[test]
    fn a_world_lives_under_the_data_dir_named_by_its_hex_id() {
        let data_dir = Path::new(r"C:\data\studio");
        let world_id = world(0xab);
        let paths = world_paths(data_dir, world_id);

        // The directory name is the id in the same lowercase hex form §5.3 puts on the
        // wire. Which file and subdirectories sit inside is `world-store`'s contract, so
        // the test asserts this crate does not invent its own layout.
        assert_eq!(paths.root(), worlds_root(data_dir).join(world_id.to_hex()));
        assert_eq!(
            paths.index(),
            paths.root().join(world_store::WORLD_INDEX_FILE)
        );
        assert_eq!(
            paths.snapshots(),
            paths.root().join(world_store::SNAPSHOT_DIR)
        );
    }
}
