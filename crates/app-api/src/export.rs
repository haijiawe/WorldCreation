//! World export and import: the `.wcexport/` directory format (JOB-0013 slice A).
//!
//! # Artifact layout
//!
//! ```text
//! <name>.wcexport/
//!   manifest.json   the only entry point: describes every other file (§4.1)
//!   world.wcsnap    authoritative snapshot container (world-store format, 55-byte header)
//!   world.json      canonical WorldState JSON, for humans and diffs — NOT authoritative
//! ```
//!
//! `manifest.json` is written last and carries `files[]` with each payload file's SHA-256 and
//! exact byte length, the snapshot's header digest (`snapshot.payload_hash`), and a
//! `content_hash` binding the whole file set (see [`content_hash_of`]). Export refuses to
//! write an artifact whose `files[]` would not describe it faithfully: every digest comes
//! from the bytes actually staged, and after the staged directory is moved into place the
//! manifest is re-read and every file re-hashed before the export is reported as successful.
//!
//! # Atomicity
//!
//! A `.wcexport` directory is built in a sibling staging directory
//! (`.<name>.tmp-<pid>-<seq>`) and moved into place with one `rename`. A failure at any point
//! removes the staging directory and leaves the destination — which must not exist yet —
//! untouched, so a partially written artifact is never visible under the export name. Export
//! deliberately refuses an existing destination instead of overwriting it: the caller can
//! delete and retry, but this code cannot know whether the existing directory is a previous
//! export or something the user wants to keep.
//!
//! # Authority on import
//!
//! `world.wcsnap` decides the world. `world.json` is only compared against it: when the JSON
//! is missing, unparseable, or describes a different state, the snapshot still wins and the
//! report says `json_mismatch = true` (§4.1). A stale text view is a fact, not an error.
//!
//! # Determinism
//!
//! Nothing here reads a wall clock. `exported_at_tick` is the world's own tick, `files[]` is
//! sorted by path, and the manifest is pretty JSON with a trailing newline, so exporting the
//! same world twice produces identical bytes.
//!
//! # Import safety
//!
//! Import never scans the artifact directory: it parses `manifest.json`, then opens exactly
//! the paths `files[]` names, in listed order. [`paths`] validates every path, rejects links
//! and case collisions, and enforces the 512 MiB / 2 GiB budgets before any file is read; each
//! file is then streamed through SHA-256 and must match the manifest. An imported world is
//! installed through the normal save sink, then re-opened from disk, and only the state that
//! actually reloads is reported.

use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;
use world_domain::WorldId;
use world_sim::WorldState;
use world_store::{SaveMeta, SaveSink, Snapshot};

use crate::catalog;
use crate::error::{ApiError, ErrorCode};

mod fate;
pub(crate) mod hash;
pub(crate) mod import;
pub(crate) mod manifest;
pub(crate) mod paths;
mod report;

pub mod cards;

pub use cards::{
    CARD_FILE, CARD_MANIFEST_SCHEMA_VERSION, CARD_REASONS, CARD_SCHEMA_VERSION, CARD_WARNINGS,
    CARDS_DIR, CHARACTER_CARD_DIR_PREFIX, CHARACTER_CARD_KIND, CREATED_BY_AI, CREATED_BY_MANUAL,
    CREATED_BY_VALUES, CharacterCard, CharacterCardDraft, CharacterCardList, CharacterCardReport,
    CharacterCardSummary, CharacterCardView, MAX_DESCRIPTION_BYTES, MAX_EPITHET_BYTES,
    MAX_NAME_BYTES, MAX_SUMMARY_BYTES, MAX_TAG_BYTES, MAX_TAGS, WARNING_BEING_NOT_IN_WORLD,
    WARNING_FROM_ANOTHER_WORLD, WORLD_CARD_DIR, WORLD_CARD_FILE, WORLD_CARD_KIND, WorldCard,
    WorldCardReport, create_character_card, export_character_card, export_world_card,
    get_character_card, import_character_card, import_world_card, list_character_cards,
};

pub use fate::{
    CHART_FILE, FATE_EXPORT_KIND, FATE_EXPORT_REASONS, FATE_EXPORT_SCHEMA_VERSION,
    FateExportReport, export_fate_chart,
};
pub use hash::sha256_hex;
pub use import::import_world;
pub use report::{ExportReport, ImportReport};

/// Computes the canonical `content_hash` for a manifest's file set.
///
/// The contract freezes `content_hash` as a 64-hex field but leaves its input to the
/// implementation, so it is defined here and exposed: the digest is the SHA-256 of
///
/// ```text
/// wcexport/1
/// <export_kind>
/// <world_id>
/// <path>\t<sha256>\t<bytes>
/// …                     (one line per file, sorted by path)
/// ```
///
/// Sorting makes the digest independent of `files[]` order; tabs and newlines cannot occur in
/// a path that [`paths::validate_relative`] accepts, so the encoding is unambiguous. Exposing
/// the function lets the release harness and any outside auditor recompute the value instead
/// of trusting this crate.
pub fn content_hash_of(
    export_kind: &str,
    world_id: &str,
    files: &[(String, String, u64)],
) -> String {
    let records: Vec<manifest::FileRecord> = files
        .iter()
        .map(|(path, sha256, bytes)| manifest::FileRecord {
            path: path.clone(),
            sha256: sha256.clone(),
            bytes: *bytes,
        })
        .collect();
    manifest::Manifest::compute_content_hash(export_kind, world_id, &records)
}

/// Exports one world as a `<destination>` `.wcexport` directory.
///
/// The source of truth is the world's latest *committed* save, read through its save index,
/// so an export never races an in-memory session: it either sees the previous committed
/// generation or the current one, never a half-applied tick.
///
/// # Errors
///
/// * [`ErrorCode::InvalidArgument`] when `world_id_hex` is not a world id, the world has no
///   committed save, or `destination` already exists / has no usable parent.
/// * [`ErrorCode::SnapshotCorrupt`] / [`ErrorCode::SnapshotVersionUnsupported`] when the
///   committed snapshot cannot be decoded by this build.
/// * [`ErrorCode::Internal`] for IO failures and for the (should-be-impossible) case where
///   the save index disagrees with the snapshot header it points at.
pub fn export_world(
    data_dir: &Path,
    destination: &Path,
    world_id_hex: &str,
    app_version: &str,
    correlation_id: &str,
) -> Result<ExportReport, ApiError> {
    // Counting seam: an attempt. A failed export must still show up in the package, because
    // "the user pressed export and it refused" is the fact support needs to see.
    let outcome = export_world_inner(
        data_dir,
        destination,
        world_id_hex,
        app_version,
        correlation_id,
    );
    crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldExport);
    if let Err(error) = &outcome {
        crate::diagnostics::record_error(error, "export_world");
    }
    outcome
}

/// The body of [`export_world`], without the counting seam.
fn export_world_inner(
    data_dir: &Path,
    destination: &Path,
    world_id_hex: &str,
    app_version: &str,
    correlation_id: &str,
) -> Result<ExportReport, ApiError> {
    let world_id = WorldId::from_hex(world_id_hex).map_err(|_| {
        ApiError::invalid_argument(
            format!("world id {world_id_hex:?} is not a 32-hex world identifier"),
            correlation_id,
        )
    })?;

    let (latest, snapshot_path) = committed_snapshot(data_dir, world_id, correlation_id)?;
    let snapshot_bytes = fs::read(&snapshot_path).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot read the snapshot {} of world {}: {error}",
                snapshot_path.display(),
                world_id.to_hex()
            ),
            correlation_id,
        )
    })?;

    let snapshot = decode_snapshot(&snapshot_bytes, correlation_id)?;
    let header = snapshot.header();
    if header.payload_hash != latest.snapshot.payload_hash
        || header.payload_len != latest.snapshot.payload_len
        || header.schema_version != latest.snapshot.schema_version.get()
    {
        return Err(ApiError::internal(
            format!(
                "the save index of world {} disagrees with the snapshot header at {}; refusing to export an unfaithful artifact",
                world_id.to_hex(),
                snapshot_path.display()
            ),
            correlation_id,
        ));
    }

    let state = decode_world_state(&snapshot, correlation_id)?;
    if state.meta.world_id != world_id {
        return Err(ApiError::internal(
            format!(
                "the committed snapshot of world {} holds world {}",
                world_id.to_hex(),
                state.meta.world_id.to_hex()
            ),
            correlation_id,
        ));
    }

    let world_json = world_json_bytes(&state, correlation_id)?;
    let mut files = vec![
        manifest::FileRecord {
            path: manifest::WORLD_SNAPSHOT.to_owned(),
            sha256: sha256_hex(&snapshot_bytes),
            bytes: snapshot_bytes.len() as u64,
        },
        manifest::FileRecord {
            path: manifest::WORLD_JSON.to_owned(),
            sha256: sha256_hex(&world_json),
            bytes: world_json.len() as u64,
        },
    ];
    files.sort_by(|left, right| left.path.cmp(&right.path));

    let world_id_hex_owned = world_id.to_hex();
    let content_hash = manifest::Manifest::compute_content_hash(
        manifest::EXPORT_KIND_WORLD,
        &world_id_hex_owned,
        &files,
    );
    let document = manifest::Manifest {
        schema_version: manifest::MANIFEST_SCHEMA_VERSION,
        export_kind: manifest::EXPORT_KIND_WORLD.to_owned(),
        exported_by: app_version.to_owned(),
        exported_at_tick: Some(state.meta.tick.to_string()),
        world_id: world_id_hex_owned.clone(),
        snapshot: manifest::SnapshotBlock {
            path: manifest::WORLD_SNAPSHOT.to_owned(),
            payload_hash: hash::to_hex(&header.payload_hash),
            payload_len: header.payload_len,
            schema_version: header.schema_version,
        },
        content_dataset_version: manifest::CONTENT_DATASET_VERSION,
        content_hash: content_hash.clone(),
        files: files.clone(),
    };
    let manifest_bytes = document.to_bytes().map_err(|error| {
        ApiError::internal(
            format!("cannot serialise manifest.json: {error}"),
            correlation_id,
        )
    })?;

    let payload: [(&str, &[u8]); 2] = [
        (manifest::WORLD_SNAPSHOT, &snapshot_bytes),
        (manifest::WORLD_JSON, &world_json),
    ];
    write_artifact(destination, &payload, &manifest_bytes, correlation_id)?;
    verify_artifact(destination, correlation_id)?;

    let bytes_written: u64 = files.iter().map(|file| file.bytes).sum();
    Ok(ExportReport {
        schema_version: manifest::MANIFEST_SCHEMA_VERSION,
        export_kind: manifest::EXPORT_KIND_WORLD.to_owned(),
        world_id: world_id_hex_owned,
        exported_at_tick: Some(state.meta.tick.to_string()),
        directory: destination.display().to_string(),
        content_hash,
        state_hash: hash::to_hex(&world_sim::state_hash(&state)),
        file_count: files.len() as u32,
        bytes_written: bytes_written.to_string(),
        correlation_id: correlation_id.to_owned(),
    })
}

/// Reads the world's latest committed save and resolves where its bytes live.
fn committed_snapshot(
    data_dir: &Path,
    world_id: WorldId,
    correlation_id: &str,
) -> Result<(SaveMeta, PathBuf), ApiError> {
    let sink = catalog::open_sink(data_dir, world_id, correlation_id)?;
    let latest = sink.latest_save(world_id).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot read the save index of world {}: {error}",
                world_id.to_hex()
            ),
            correlation_id,
        )
    })?;
    let Some(latest) = latest else {
        return Err(ApiError::invalid_argument(
            format!(
                "world {} has no committed save to export",
                world_id.to_hex()
            ),
            correlation_id,
        ));
    };
    let path = sink.resolve(&latest.snapshot.path).map_err(|error| {
        ApiError::internal(
            format!(
                "the save index of world {} points at snapshot {:?}, which cannot be resolved: {error}",
                world_id.to_hex(),
                latest.snapshot.path
            ),
            correlation_id,
        )
    })?;
    Ok((latest, path))
}

/// Decodes a snapshot container, refusing an unsupported schema before the payload.
///
/// The header is inspected first so an artifact written by a newer build reports
/// [`ErrorCode::SnapshotVersionUnsupported`] rather than a generic corruption error.
pub(crate) fn decode_snapshot(bytes: &[u8], correlation_id: &str) -> Result<Snapshot, ApiError> {
    let header = Snapshot::inspect_header(bytes).map_err(|error| {
        ApiError::new(
            ErrorCode::SnapshotCorrupt,
            format!("snapshot container is corrupt: {error}"),
            correlation_id,
        )
    })?;
    if !world_store::SUPPORTED_SCHEMA_VERSIONS.contains(&header.schema_version) {
        return Err(ApiError::new(
            ErrorCode::SnapshotVersionUnsupported,
            format!(
                "snapshot schema version {} is not supported by this build (supported: {:?})",
                header.schema_version,
                world_store::SUPPORTED_SCHEMA_VERSIONS
            ),
            correlation_id,
        ));
    }
    Snapshot::decode_file(bytes).map_err(|error| {
        ApiError::new(
            ErrorCode::SnapshotCorrupt,
            format!("snapshot container is corrupt: {error}"),
            correlation_id,
        )
    })
}

/// Decodes the world payload of a snapshot that already passed header checks.
pub(crate) fn decode_world_state(
    snapshot: &Snapshot,
    correlation_id: &str,
) -> Result<WorldState, ApiError> {
    snapshot.decode_typed::<WorldState>().map_err(|error| {
        ApiError::new(
            ErrorCode::SnapshotCorrupt,
            format!("snapshot payload is not a decodable world state: {error}"),
            correlation_id,
        )
    })
}

/// Pretty-prints a world state as `world.json` bytes (trailing newline).
pub(crate) fn world_json_bytes(
    state: &WorldState,
    correlation_id: &str,
) -> Result<Vec<u8>, ApiError> {
    let mut bytes = serde_json::to_vec_pretty(state).map_err(|error| {
        ApiError::internal(
            format!("cannot serialise the world state as JSON: {error}"),
            correlation_id,
        )
    })?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Maps a filesystem audit outcome onto the contract's error shape.
///
/// Frozen path-safety reasons travel in `details.reason`; a plain IO failure (missing listed
/// file, access denied) is still `INVALID_ARGUMENT` but carries no reason, because inventing
/// one would silently widen the closed reason set.
pub(crate) fn audit_error(audit: paths::Audit, context: &str, correlation_id: &str) -> ApiError {
    match audit {
        paths::Audit::Rejected(rejection) => {
            ApiError::invalid_argument(format!("{context}: {}", rejection.message), correlation_id)
                .with_details(json!({ "reason": rejection.reason.as_str() }))
        }
        paths::Audit::Io(error) => {
            ApiError::invalid_argument(format!("{context}: {error}"), correlation_id)
        }
    }
}

/// Maps a manifest validation failure onto the contract's error shape.
pub(crate) fn manifest_error(error: manifest::ManifestError, correlation_id: &str) -> ApiError {
    match error {
        manifest::ManifestError::Invalid(message) => ApiError::invalid_argument(
            format!("manifest.json is invalid: {message}"),
            correlation_id,
        ),
        manifest::ManifestError::Rejected(rejection) => ApiError::invalid_argument(
            format!("manifest.json is invalid: {}", rejection.message),
            correlation_id,
        )
        .with_details(json!({ "reason": rejection.reason.as_str() })),
    }
}

/// A sequence number that keeps staging directory names unique within one process.
fn next_staging_sequence() -> u64 {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    SEQUENCE.fetch_add(1, Ordering::Relaxed)
}

/// Stages every payload file plus the manifest in a sibling directory and renames it into
/// place.
///
/// The manifest is written last, after every file it describes exists, so a staged directory
/// is never mistaken for a complete artifact.
pub(crate) fn write_artifact(
    destination: &Path,
    payload: &[(&str, &[u8])],
    manifest_bytes: &[u8],
    correlation_id: &str,
) -> Result<(), ApiError> {
    if destination.exists() {
        return Err(ApiError::invalid_argument(
            format!(
                "export destination {} already exists; delete it before exporting",
                destination.display()
            ),
            correlation_id,
        ));
    }
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .ok_or_else(|| {
            ApiError::invalid_argument(
                format!(
                    "export destination {} is not a path inside a directory",
                    destination.display()
                ),
                correlation_id,
            )
        })?;
    if !parent.is_dir() {
        return Err(ApiError::invalid_argument(
            format!(
                "export destination parent {} is not an existing directory",
                parent.display()
            ),
            correlation_id,
        ));
    }
    let name = destination
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| {
            ApiError::invalid_argument(
                format!(
                    "export destination {} has no directory name",
                    destination.display()
                ),
                correlation_id,
            )
        })?;

    let staging = parent.join(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        next_staging_sequence()
    ));
    fs::create_dir(&staging).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot create the export staging directory {}: {error}",
                staging.display()
            ),
            correlation_id,
        )
    })?;

    let staged = (|| {
        for (relative, bytes) in payload {
            write_staged_file(&staging, relative, bytes, correlation_id)?;
        }
        write_staged_file(
            &staging,
            manifest::MANIFEST_FILE,
            manifest_bytes,
            correlation_id,
        )
    })();
    if let Err(error) = staged {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }

    match fs::rename(&staging, destination) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            if destination.exists() {
                Err(ApiError::invalid_argument(
                    format!(
                        "export destination {} appeared while exporting; refusing to overwrite it",
                        destination.display()
                    ),
                    correlation_id,
                ))
            } else {
                Err(ApiError::internal(
                    format!(
                        "cannot move the staged export {} into place at {}: {error}",
                        staging.display(),
                        destination.display()
                    ),
                    correlation_id,
                ))
            }
        }
    }
}

/// Writes one staged file, creating its parent directory if the path has one.
fn write_staged_file(
    staging: &Path,
    relative: &str,
    bytes: &[u8],
    correlation_id: &str,
) -> Result<(), ApiError> {
    let target = staging.join(relative);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            ApiError::internal(
                format!(
                    "cannot create the staging directory {}: {error}",
                    parent.display()
                ),
                correlation_id,
            )
        })?;
    }
    let mut file = File::create(&target).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot create the staged file {}: {error}",
                target.display()
            ),
            correlation_id,
        )
    })?;
    file.write_all(bytes).map_err(|error| {
        ApiError::internal(
            format!("cannot write the staged file {}: {error}", target.display()),
            correlation_id,
        )
    })?;
    file.sync_all().map_err(|error| {
        ApiError::internal(
            format!("cannot flush the staged file {}: {error}", target.display()),
            correlation_id,
        )
    })
}

/// Re-reads a finished artifact and proves its `manifest.json` describes it exactly.
///
/// This is the check that makes "no half-written artifact" observable: export only reports
/// success once the artifact on disk validates as an artifact, with every file's digest and
/// length matching the manifest that ships beside it.
fn verify_artifact(destination: &Path, correlation_id: &str) -> Result<(), ApiError> {
    let manifest_path = destination.join(manifest::MANIFEST_FILE);
    let bytes = fs::read(&manifest_path).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot re-read the written manifest {}: {error}",
                manifest_path.display()
            ),
            correlation_id,
        )
    })?;
    let document = manifest::Manifest::parse(&bytes).map_err(|error| {
        ApiError::internal(
            format!(
                "the written artifact does not validate as a .wcexport: {}",
                error.message()
            ),
            correlation_id,
        )
    })?;
    for file in &document.files {
        let path = destination.join(&file.path);
        let (digest, bytes_read) = hash::sha256_file_hex(&path).map_err(|error| {
            ApiError::internal(
                format!(
                    "cannot verify the written artifact entry {}: {error}",
                    path.display()
                ),
                correlation_id,
            )
        })?;
        if digest != file.sha256 || bytes_read != file.bytes {
            return Err(ApiError::internal(
                format!(
                    "the written artifact entry {:?} does not match its manifest.json record ({bytes_read} bytes / {digest})",
                    file.path
                ),
                correlation_id,
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_hash_is_stable_across_file_order() {
        let files = vec![
            ("world.json".to_owned(), "1".repeat(64), 10u64),
            ("world.wcsnap".to_owned(), "2".repeat(64), 55u64),
        ];
        let mut reversed = files.clone();
        reversed.reverse();

        let expected = content_hash_of("world", &"ab".repeat(16), &files);
        assert_eq!(
            expected,
            content_hash_of("world", &"ab".repeat(16), &reversed)
        );
        assert_eq!(expected.len(), 64);

        // Every bound field matters.
        assert_ne!(
            expected,
            content_hash_of("character", &"ab".repeat(16), &files)
        );
        assert_ne!(expected, content_hash_of("world", &"cd".repeat(16), &files));
        let mut changed = files.clone();
        changed[0].2 += 1;
        assert_ne!(
            expected,
            content_hash_of("world", &"ab".repeat(16), &changed)
        );
    }
}
