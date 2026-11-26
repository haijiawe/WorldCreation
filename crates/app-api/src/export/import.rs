//! Import of a `.wcexport/` directory into the local data directory (JOB-0013 §4.2).
//!
//! The order of operations *is* the security property:
//!
//! 1. the artifact root must be a real directory (not a link);
//! 2. `manifest.json` is read through the same path audit as any payload file, parsed
//!    strictly, and fully validated — schema, kind, world id, snapshot description, every
//!    `files[]` path, case-insensitive collisions, per-file and total size budgets, and the
//!    `content_hash` binding;
//! 3. only then is each listed path opened, in listed order, and streamed through SHA-256
//!    against the declared digest and byte count. Nothing outside `files[]` is ever opened,
//!    and the directory is never scanned;
//! 4. the snapshot container is decoded and its header is cross-checked against
//!    `manifest.snapshot` before the payload is trusted;
//! 5. `world.json` is *compared*, never trusted: the snapshot wins and a disagreement is
//!    reported as `json_mismatch = true`;
//! 6. the world is installed through the ordinary save sink into a fresh world directory,
//!    re-opened from disk, and the state that actually reloads is what the report describes.
//!
//! Steps 3–6 run against a world directory that is deleted again if anything fails, so a
//! failed import never leaves a half-installed world behind.

use std::fs;
use std::path::Path;

use world_domain::WorldId;
use world_sim::WorldSession;
use world_store::{SaveMeta, SaveSink, SqliteSaveSink};

use crate::catalog;
use crate::error::{ApiError, ErrorCode};

use super::hash::{self, sha256_file_hex};
use super::manifest::{self, Manifest};
use super::paths;
use super::report::ImportReport;
use super::{audit_error, decode_snapshot, decode_world_state, manifest_error};

/// Imports the artifact at `source` and installs it as a world under `data_dir`.
///
/// # Errors
///
/// * [`ErrorCode::InvalidArgument`] for anything wrong with the artifact or the request: not
///   a directory, an unreadable `manifest.json`, an unsupported manifest schema, a payload
///   file that fails its digest or length check, a snapshot that disagrees with the manifest,
///   a snapshot holding a different world than the manifest names, a path-safety violation
///   (with `details.reason`), or an already-installed world id.
/// * [`ErrorCode::SnapshotVersionUnsupported`] when the snapshot schema is newer than this
///   build understands.
/// * [`ErrorCode::SnapshotCorrupt`] when the container or its payload cannot be decoded.
/// * [`ErrorCode::Internal`] for IO failures while writing into the data directory.
pub fn import_world(
    data_dir: &Path,
    source: &Path,
    correlation_id: &str,
) -> Result<ImportReport, ApiError> {
    // Counting seam: an attempt, for the same reason `export_world` counts attempts.
    let outcome = import_world_inner(data_dir, source, correlation_id);
    crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldImport);
    if let Err(error) = &outcome {
        crate::diagnostics::record_error(error, "import_world");
    }
    outcome
}

/// The body of [`import_world`], without the counting seam.
fn import_world_inner(
    data_dir: &Path,
    source: &Path,
    correlation_id: &str,
) -> Result<ImportReport, ApiError> {
    paths::ensure_artifact_directory(source).map_err(|audit| {
        audit_error(
            audit,
            &format!("export artifact {} cannot be imported", source.display()),
            correlation_id,
        )
    })?;

    let manifest_path =
        paths::audit_relative_file(source, manifest::MANIFEST_FILE).map_err(|audit| {
            audit_error(
                audit,
                &format!(
                    "export artifact {} has no readable manifest.json",
                    source.display()
                ),
                correlation_id,
            )
        })?;
    let manifest_bytes = fs::read(&manifest_path).map_err(|error| {
        ApiError::invalid_argument(
            format!(
                "cannot read {} from the export artifact: {error}",
                manifest_path.display()
            ),
            correlation_id,
        )
    })?;
    let document =
        Manifest::parse(&manifest_bytes).map_err(|error| manifest_error(error, correlation_id))?;

    // Only listed paths are ever opened, and each is verified before its bytes are used.
    let mut total: u64 = 0;
    let mut snapshot_bytes: Option<Vec<u8>> = None;
    let mut world_json_bytes: Option<Vec<u8>> = None;
    for file in &document.files {
        let path = paths::audit_relative_file(source, &file.path).map_err(|audit| {
            audit_error(
                audit,
                &format!("artifact entry {:?} cannot be opened", file.path),
                correlation_id,
            )
        })?;
        let (digest, bytes_read) = sha256_file_hex(&path).map_err(|error| {
            ApiError::invalid_argument(
                format!("cannot read artifact entry {:?}: {error}", file.path),
                correlation_id,
            )
        })?;
        if bytes_read != file.bytes {
            return Err(ApiError::invalid_argument(
                format!(
                    "artifact entry {:?} is {bytes_read} bytes, but manifest.json declares {}",
                    file.path, file.bytes
                ),
                correlation_id,
            ));
        }
        if digest != file.sha256 {
            return Err(ApiError::invalid_argument(
                format!(
                    "artifact entry {:?} fails its sha256 check: manifest.json declares {}, the file hashes to {digest}",
                    file.path, file.sha256
                ),
                correlation_id,
            ));
        }
        total = total.saturating_add(bytes_read);

        match file.path.as_str() {
            manifest::WORLD_SNAPSHOT => {
                snapshot_bytes = Some(fs::read(&path).map_err(|error| {
                    ApiError::invalid_argument(
                        format!("cannot read artifact entry {:?}: {error}", file.path),
                        correlation_id,
                    )
                })?);
            }
            manifest::WORLD_JSON => {
                world_json_bytes = Some(fs::read(&path).map_err(|error| {
                    ApiError::invalid_argument(
                        format!("cannot read artifact entry {:?}: {error}", file.path),
                        correlation_id,
                    )
                })?);
            }
            _ => {}
        }
    }

    let snapshot_bytes = snapshot_bytes.ok_or_else(|| {
        ApiError::invalid_argument(
            "manifest.json does not cover world.wcsnap, the authoritative payload",
            correlation_id,
        )
    })?;
    let snapshot = decode_snapshot(&snapshot_bytes, correlation_id)?;
    let header = snapshot.header();
    if hash::to_hex(&header.payload_hash) != document.snapshot.payload_hash
        || header.payload_len != document.snapshot.payload_len
        || header.schema_version != document.snapshot.schema_version
    {
        return Err(ApiError::invalid_argument(
            format!(
                "manifest.json and world.wcsnap disagree about the snapshot: manifest says {} bytes / {} / schema {}, the container header says {} bytes / {} / schema {}",
                document.snapshot.payload_len,
                document.snapshot.payload_hash,
                document.snapshot.schema_version,
                header.payload_len,
                hash::to_hex(&header.payload_hash),
                header.schema_version
            ),
            correlation_id,
        ));
    }

    let state = decode_world_state(&snapshot, correlation_id)?;
    let world_id = WorldId::from_hex(&document.world_id).map_err(|_| {
        ApiError::invalid_argument(
            format!(
                "manifest world_id {:?} is not a 32-hex world identifier",
                document.world_id
            ),
            correlation_id,
        )
    })?;
    if state.meta.world_id != world_id {
        return Err(ApiError::invalid_argument(
            format!(
                "manifest names world {}, but the snapshot holds world {}",
                document.world_id,
                state.meta.world_id.to_hex()
            ),
            correlation_id,
        ));
    }

    // The snapshot wins; a stale or edited world.json is reported, never repaired silently.
    let json_mismatch = match &world_json_bytes {
        None => true,
        Some(bytes) => match serde_json::from_slice::<serde_json::Value>(bytes) {
            Ok(value) => {
                let expected = serde_json::to_value(&state).map_err(|error| {
                    ApiError::internal(
                        format!("cannot compare world.json with the snapshot: {error}"),
                        correlation_id,
                    )
                })?;
                value != expected
            }
            Err(_) => true,
        },
    };

    let world_paths = catalog::world_paths(data_dir, world_id);
    if world_paths.root().exists() {
        return Err(ApiError::invalid_argument(
            format!(
                "world {} already exists at {}; delete it before importing",
                world_id.to_hex(),
                world_paths.root().display()
            ),
            correlation_id,
        ));
    }
    world_paths.create_save_dirs().map_err(|error| {
        ApiError::internal(
            format!(
                "cannot create the world directory {}: {error}",
                world_paths.root().display()
            ),
            correlation_id,
        )
    })?;

    // From here on, any failure removes the world directory again.
    let mut install = WorldInstall::arm(world_paths.root().to_path_buf());

    let mut sink =
        SqliteSaveSink::open(&world_paths.index(), &world_paths.snapshots()).map_err(|error| {
            ApiError::internal(
                format!(
                    "cannot open the save index {} for the imported world: {error}",
                    world_paths.index().display()
                ),
                correlation_id,
            )
        })?;
    let tick = state.meta.tick;
    let revision = state.meta.revision;
    let reference = sink
        .write_snapshot(world_id, tick, revision, snapshot.payload())
        .map_err(|error| {
            ApiError::internal(
                format!("cannot write the imported snapshot: {error}"),
                correlation_id,
            )
        })?;
    sink.commit_pointer(&SaveMeta {
        world_id,
        tick,
        revision,
        snapshot: reference,
        // `0` asks the sink for the next generation of a fresh world (this is its first save).
        generation: 0,
    })
    .map_err(|error| {
        ApiError::internal(
            format!("cannot commit the imported save: {error}"),
            correlation_id,
        )
    })?;

    let registry = world_sim::default_registry().map_err(|error| {
        ApiError::internal(
            format!("cannot build the system registry for the imported world: {error}"),
            correlation_id,
        )
    })?;
    let session = WorldSession::open(world_id, registry, sink).map_err(|error| {
        ApiError::new(
            ErrorCode::SnapshotCorrupt,
            format!("the imported world does not load back from disk: {error}"),
            correlation_id,
        )
    })?;
    let loaded = session.world();
    if loaded.meta.world_id != world_id {
        return Err(ApiError::internal(
            format!(
                "the imported world directory holds world {} instead of {}",
                loaded.meta.world_id.to_hex(),
                world_id.to_hex()
            ),
            correlation_id,
        ));
    }
    let state_hash = hash::to_hex(&world_sim::state_hash(loaded));
    let loaded_tick = loaded.meta.tick.to_string();
    let loaded_revision = loaded.meta.revision.to_string();
    install.disarm();
    drop(session);

    Ok(ImportReport {
        schema_version: document.schema_version,
        export_kind: document.export_kind.clone(),
        world_id: world_id.to_hex(),
        tick: loaded_tick,
        revision: loaded_revision,
        snapshot_schema_version: header.schema_version,
        state_hash,
        json_mismatch,
        file_count: document.files.len() as u32,
        bytes_imported: total.to_string(),
        correlation_id: correlation_id.to_owned(),
    })
}

/// Removes a world directory again unless the import completed.
///
/// The guard is armed as soon as the directory is created, so every early return below it —
/// including a panic-free error path — cleans up instead of leaving a world that the index
/// cannot load.
pub(crate) struct WorldInstall {
    root: std::path::PathBuf,
    armed: bool,
}

impl WorldInstall {
    /// 守卫生效：目录一旦建出来，之后的任何失败都会把它删掉。
    pub(crate) fn arm(root: std::path::PathBuf) -> Self {
        Self { root, armed: true }
    }

    /// Keeps the directory (the import succeeded).
    pub(crate) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for WorldInstall {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}
