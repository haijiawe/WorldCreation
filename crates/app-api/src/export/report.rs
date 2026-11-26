//! Cross-IPC reports for `export_world` and `import_world` (JOB-0013 §4.1/§4.2).
//!
//! These are the only world-shaped values that leave `app-api` for the studio host: the
//! command layer hands them to the frontend and logs the correlation id. Both are flat,
//! JSON-safe (no `u64` on the wire) and generated into `packages/contracts` by
//! `just generate`, so a field change cannot silently drift from the TypeScript side.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What `export_world` produced.
///
/// The artifact itself is a directory; `directory` is where it landed and `content_hash` is
/// the manifest's binding digest, so a caller can log something it can later verify without
/// opening the artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ExportReport {
    /// Manifest schema version written (`1` today).
    pub schema_version: u32,
    /// Export kind written (`"world"` for this slice).
    pub export_kind: String,
    /// World identifier, 32 hex digits.
    pub world_id: String,
    /// World tick the artifact was exported at, as a decimal string; never a wall clock.
    pub exported_at_tick: Option<String>,
    /// Absolute path of the written `.wcexport` directory.
    pub directory: String,
    /// `manifest.json`'s `content_hash`.
    pub content_hash: String,
    /// `blake3` state hash of the exported world, 64 hex digits.
    pub state_hash: String,
    /// Number of payload files written (`files[]` length).
    pub file_count: u32,
    /// Total payload bytes written, decimal string.
    pub bytes_written: String,
    /// Correlation id of the command that produced this report.
    pub correlation_id: String,
}

/// What `import_world` installed.
///
/// `json_mismatch` is reported, never hidden: the snapshot is authoritative, so a stale or
/// hand-edited `world.json` is a fact the caller must be able to see (§4.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ImportReport {
    /// Manifest schema version read (`1` today).
    pub schema_version: u32,
    /// Export kind read from the manifest.
    pub export_kind: String,
    /// World identifier, 32 hex digits.
    pub world_id: String,
    /// Tick of the imported world, decimal string.
    pub tick: String,
    /// Revision of the imported world, decimal string.
    pub revision: String,
    /// Snapshot schema version of the imported payload.
    pub snapshot_schema_version: u32,
    /// `blake3` state hash of the world as installed and reloaded from disk.
    pub state_hash: String,
    /// True when `world.json` was absent, unparseable, or disagreed with the snapshot.
    pub json_mismatch: bool,
    /// Number of payload files verified (`files[]` length).
    pub file_count: u32,
    /// Total payload bytes verified, decimal string.
    pub bytes_imported: String,
    /// Correlation id of the command that produced this report.
    pub correlation_id: String,
}
