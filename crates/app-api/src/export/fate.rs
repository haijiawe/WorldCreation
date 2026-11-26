//! Fate-chart export (CAP-097): one being's 命盘 as a self-describing directory.
//!
//! # Artifact layout
//!
//! ```text
//! <data_dir>/worlds/<world-hex>/exports/fate-<being-base32>/
//!   manifest.json   the entry point: engine version, chart schema version, files[]
//!   chart.json      the `FateChart` fate-engine computed, every field it carries
//! ```
//!
//! `manifest.json` is written last and carries `files[]` with the payload file's SHA-256 and
//! exact byte length plus a `content_hash` binding the whole file set. The digest reuses
//! [`super::content_hash_of`], the same canonical algorithm a `.wcexport` uses, so the
//! workspace keeps exactly one content-hash definition instead of a second, subtly different
//! one. After the staged directory is moved into place the manifest is re-read and the chart
//! re-hashed before the export is reported as successful.
//!
//! # A chart is a derived view, not world state
//!
//! `FateChart` never enters `WorldState` and this slice changes no `SchemaVersion`: the chart
//! is recomputed from the world's latest committed save on every call, and the artifact is a
//! record of that computation, not a source of truth.
//!
//! # Determinism
//!
//! Nothing here reads a wall clock, a system time zone or a random source, and nothing
//! iterates a hash map. The artifact holds no timestamp and no world tick: the manifest
//! records *what* was computed (engine version, chart schema version, world id, being id, file
//! digests), never *when*. The same `(world_id, being_id)` therefore exports to the same bytes
//! on every call, on every machine, at every tick — which is what makes a re-export a reported
//! no-op instead of a churn (see [`export_fate_chart`]'s idempotency rule).
//!
//! # The birth input is a documented proxy
//!
//! A being has no birth record in the world state, and a world carries no geography, so there
//! is no true solar birth time to hand fate-engine. Rather than invent a wall-clock "now"
//! (which would make the chart change every tick and the artifact irreproducible), the birth
//! input is derived deterministically from stable world facts — `world_id`, the world seed and
//! the being's id — and the derived value is written into `chart.json` under `input`, where a
//! reader can see exactly which birth the chart came from. This is the same honest-proxy
//! posture fate-engine takes for its 代理农历: the proxy is stated, not hidden.
//!
//! # Known gaps (recorded in `jobs/JOB-0020-fate-chart-export/verification.md`)
//!
//! * `FateChart` does not carry 五行局 or 命宫's branch number, so those two are not exported.
//!   Both are computed inside `fate_engine::ziwei` and then discarded; delivering them needs
//!   two fields on `ZiweiChart`, which is outside this slice's frozen seam.
//! * There is no UI: this slice stops at the IPC boundary.
//! * Chart export is one being at a time; there is no batch export.
//! * The proxy clock is UTC (offset `0`) and the proxy birth has no longitude, because a world
//!   has neither a time zone nor a place on a globe.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use world_domain::{EntityId, EntityKind, LocalDateTime, Tick, WorldClock, WorldId};
use world_sim::WorldState;

use crate::error::ApiError;

use super::hash;
use super::manifest::FileRecord;
use super::paths;
use super::{
    committed_snapshot, content_hash_of, decode_snapshot, decode_world_state, write_artifact,
};

/// Schema version of a fate-chart artifact's `manifest.json`.
///
/// Independent of the `.wcexport` manifest schema: the two artifacts describe different
/// things, and pinning them to one number would force a needless bump on both whenever either
/// grows a field.
pub const FATE_EXPORT_SCHEMA_VERSION: u32 = 1;

/// The `export_kind` stamped into the manifest.
///
/// Already a legal `.wcexport` kind, so a reader that knows one manifest vocabulary can read
/// this one too without learning a second.
pub const FATE_EXPORT_KIND: &str = "chart";

/// The one payload file, named beside `manifest.json`.
pub const CHART_FILE: &str = "chart.json";

/// Directory under the world root that holds every export of that world.
pub const EXPORTS_DIR: &str = "exports";

/// Prefix of a fate-chart artifact's directory name.
pub const ARTIFACT_PREFIX: &str = "fate-";

/// The world id does not name a world this profile holds.
pub const REASON_WORLD_NOT_FOUND: &str = "world-not-found";
/// The being id is not an entity id, or the world holds no such being.
pub const REASON_BEING_NOT_FOUND: &str = "being-not-found";
/// The being exists but is dead; a chart is cast for the living.
pub const REASON_BEING_NOT_ALIVE: &str = "being-not-alive";
/// The destination cannot be created, is occupied by a different artifact, or failed mid-write.
pub const REASON_DESTINATION_NOT_WRITABLE: &str = "destination-not-writable";
/// The artifact would exceed the per-file or total byte budget.
pub const REASON_TOO_LARGE: &str = "too-large";
/// The being id is path-shaped in a way that could leave the exports root.
pub const REASON_PATH_ESCAPE: &str = "path-escape";
/// The exports root resolves somewhere it should not.
pub const REASON_SYMLINK: &str = "symlink";
/// Two artifact names would differ only by case.
pub const REASON_CASE_COLLISION: &str = "case-collision";
/// The exports root exists but is not a directory.
pub const REASON_NOT_A_DIRECTORY: &str = "not-a-directory";

/// Why a fate-chart export was refused: the closed set.
///
/// Every refusal is one of these strings, carried in `ApiError.details.reason`. Five of them
/// (`too-large`, `path-escape`, `symlink`, `case-collision`, `not-a-directory`) are literally
/// [`RejectReason::as_str`] values — the CAP-093 path-safety vocabulary, reused rather than
/// re-spelled, so one auditor reading either artifact sees one set of words.
pub const FATE_EXPORT_REASONS: [&str; 9] = [
    REASON_WORLD_NOT_FOUND,
    REASON_BEING_NOT_FOUND,
    REASON_BEING_NOT_ALIVE,
    REASON_DESTINATION_NOT_WRITABLE,
    REASON_TOO_LARGE,
    REASON_PATH_ESCAPE,
    REASON_SYMLINK,
    REASON_CASE_COLLISION,
    REASON_NOT_A_DIRECTORY,
];

/// Bumped into the birth-proxy digest domain so a change of derivation shows up as a different
/// chart rather than silently reshaping every existing one.
const BIRTH_PROXY_DOMAIN: &[u8] = b"fate-chart-proxy/1";

/// Name of the proxy calendar's epoch, recorded inside `chart.json` under `input.clock`.
const BIRTH_PROXY_EPOCH: &str = "fate-proxy-solar";

/// What `export_fate_chart` produced.
///
/// The artifact is a directory; `directory` is where it landed, `content_hash` is the
/// manifest's binding digest and `chart_hash` is the digest of `chart.json`, so a caller can
/// log something it can later verify without opening the artifact. Everything a `u64` would put
/// on the wire is a decimal string, and nothing here is a wall clock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct FateExportReport {
    /// Manifest schema version written (`1` today).
    pub schema_version: u32,
    /// Export kind written (`"chart"` for this slice).
    pub export_kind: String,
    /// World identifier, 32 hex digits.
    pub world_id: String,
    /// Being identifier, canonical 26-character base32 (upper case).
    pub being_id: String,
    /// Version of `chart.json`'s shape (`fate_engine::CHART_SCHEMA_VERSION`).
    pub chart_schema_version: u32,
    /// Version of the engine that computed the chart (`fate_engine::ENGINE_VERSION`).
    pub generator_version: String,
    /// Absolute path of the written artifact directory.
    pub directory: String,
    /// `manifest.json`'s `content_hash`: binds the whole file set.
    pub content_hash: String,
    /// SHA-256 of `chart.json`, 64 hex digits.
    pub chart_hash: String,
    /// Number of payload files written (`files[]` length).
    pub file_count: u32,
    /// Total payload bytes written, decimal string.
    pub bytes_written: String,
    /// Whether this call wrote the artifact (`false` when an identical one already existed).
    pub created: bool,
    /// World tick of the committed save the chart was derived from, decimal string.
    ///
    /// Reported for auditability only: it is deliberately NOT in the artifact, because a natal
    /// chart must not change when the world ticks.
    pub source_tick: String,
    /// World revision of the committed save the chart was derived from, decimal string.
    pub source_revision: String,
    /// Correlation id of the command that produced this report.
    pub correlation_id: String,
}

/// The artifact's `manifest.json`.
///
/// Written only after every file it describes exists, and re-read + re-validated after the
/// staged directory is moved into place. Field order is the serialised order, so two runs over
/// the same facts produce the same bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FateManifest {
    /// `FATE_EXPORT_SCHEMA_VERSION` at write time.
    schema_version: u32,
    /// `FATE_EXPORT_KIND` at write time.
    export_kind: String,
    /// `fate_engine::ENGINE_VERSION` at write time: which engine re-runs to this chart.
    generator_version: String,
    /// `fate_engine::CHART_SCHEMA_VERSION` at write time: the shape of `chart.json`.
    chart_schema_version: u32,
    /// World identifier, 32 lower-case hex digits.
    world_id: String,
    /// Being identifier, canonical 26-character base32.
    being_id: String,
    /// Canonical digest binding `export_kind`, `world_id` and `files[]`.
    content_hash: String,
    /// Every payload file, sorted by path.
    files: Vec<FileRecord>,
}

/// Byte budgets for one artifact.
///
/// Defaulted from the CAP-093 constants so production and `.wcexport` share one ceiling, and
/// injectable so the over-budget branch is reachable in a test without allocating 512 MiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Budget {
    max_file_bytes: u64,
    max_total_bytes: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            max_file_bytes: paths::MAX_FILE_BYTES,
            max_total_bytes: paths::MAX_TOTAL_BYTES,
        }
    }
}

/// Exports one being's fate chart as a directory under the world's `exports/`.
///
/// The source of truth is the world's latest *committed* save, read through its save index, so
/// the chart never reflects a half-applied tick.
///
/// # Idempotency
///
/// Exporting the same `(world_id, being_id)` again is not an error: when the artifact already
/// on disk is byte-identical to what this call computed, the report says `created = false` and
/// nothing is rewritten. When it differs (an older engine, a hand-edited file), the export is
/// refused rather than overwritten — this code cannot tell a stale chart the user is keeping
/// from one it may delete.
///
/// # Errors
///
/// Every refusal is [`crate::ErrorCode::InvalidArgument`] carrying a stable string in
/// `details.reason`, drawn from [`FATE_EXPORT_REASONS`]:
///
/// * `world-not-found` — no world directory, or no committed save, for `world_id_hex`;
/// * `being-not-found` — `being_id_text` is not an entity id, or the world holds no such being;
/// * `being-not-alive` — the being's record says it is dead (mirrors `world_sim::applier`'s
///   `NotAlive` refusal: a corpse gains nothing, and a chart of a life that ended is a
///   historical question, not an export);
/// * `path-escape` / `symlink` / `case-collision` / `not-a-directory` — the CAP-093 path-safety
///   vocabulary, applied to the being id and to the exports root;
/// * `destination-not-writable` — the exports root or the artifact directory cannot be created,
///   or is occupied by a different artifact;
/// * `too-large` — the chart exceeds the per-file or total byte budget.
///
/// [`crate::ErrorCode::Internal`] is reserved for a self-inconsistency the caller cannot fix: a
/// committed snapshot that does not decode, or a written artifact that fails its own
/// verification.
pub fn export_fate_chart(
    data_dir: &Path,
    world_id_hex: &str,
    being_id_text: &str,
    correlation_id: &str,
) -> Result<FateExportReport, ApiError> {
    export_fate_chart_with_budget(
        data_dir,
        world_id_hex,
        being_id_text,
        correlation_id,
        Budget::default(),
    )
}

/// [`export_fate_chart`] with an injectable byte budget, so `too-large` is testable.
fn export_fate_chart_with_budget(
    data_dir: &Path,
    world_id_hex: &str,
    being_id_text: &str,
    correlation_id: &str,
    budget: Budget,
) -> Result<FateExportReport, ApiError> {
    let world_id = WorldId::from_hex(world_id_hex).map_err(|_| {
        reason_error(
            REASON_WORLD_NOT_FOUND,
            format!("world id {world_id_hex:?} is not a 32-hex world identifier"),
            correlation_id,
        )
    })?;

    // Path safety first: a path-shaped being id is reported as the frozen path-safety reason,
    // not as a lookup failure, because the caller's mistake is the shape of the string.
    paths::validate_relative(being_id_text).map_err(|rejection| {
        super::audit_error(
            paths::Audit::Rejected(rejection),
            "being id",
            correlation_id,
        )
    })?;
    let being_id = EntityId::from_base32(being_id_text).map_err(|_| {
        reason_error(
            REASON_BEING_NOT_FOUND,
            format!("being id {being_id_text:?} is not a 26-character entity identifier"),
            correlation_id,
        )
    })?;
    if being_id.kind() != EntityKind::Being {
        return Err(reason_error(
            REASON_BEING_NOT_FOUND,
            format!(
                "entity {} is a {:?}, not a being",
                being_id.to_base32(),
                being_id.kind()
            ),
            correlation_id,
        ));
    }

    let world_root = crate::catalog::world_paths(data_dir, world_id)
        .root()
        .to_path_buf();
    match fs::symlink_metadata(&world_root) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Err(reason_error(
                REASON_WORLD_NOT_FOUND,
                format!(
                    "world {} has an entry at {} that is not a directory",
                    world_id.to_hex(),
                    world_root.display()
                ),
                correlation_id,
            ));
        }
        Err(error) => {
            return Err(reason_error(
                REASON_WORLD_NOT_FOUND,
                format!(
                    "world {} has no directory at {}: {error}",
                    world_id.to_hex(),
                    world_root.display()
                ),
                correlation_id,
            ));
        }
    }

    let (latest, snapshot_path) =
        committed_snapshot(data_dir, world_id, correlation_id).map_err(|error| {
            if error.code == crate::ErrorCode::InvalidArgument {
                // `committed_snapshot`'s only INVALID_ARGUMENT is "no committed save": a world
                // directory with nothing to derive from is, for an exporter, not a world.
                reason_error(REASON_WORLD_NOT_FOUND, error.message, correlation_id)
            } else {
                error
            }
        })?;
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
                "the save index of world {} disagrees with the snapshot header at {}; refusing to derive a chart from an unfaithful save",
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

    let being = state.society.beings.get(&being_id).ok_or_else(|| {
        reason_error(
            REASON_BEING_NOT_FOUND,
            format!(
                "world {} holds no being {}",
                world_id.to_hex(),
                being_id.to_base32()
            ),
            correlation_id,
        )
    })?;
    if !being.alive {
        return Err(reason_error(
            REASON_BEING_NOT_ALIVE,
            format!(
                "being {} of world {} is dead; a chart is cast for the living",
                being_id.to_base32(),
                world_id.to_hex()
            ),
            correlation_id,
        ));
    }

    let input = derive_birth_input(&state, being_id);
    let chart = fate_engine::compute_chart(&input).map_err(|error| {
        ApiError::internal(
            format!(
                "the derived birth input of being {} is not representable: {error}",
                being_id.to_base32()
            ),
            correlation_id,
        )
    })?;
    let chart_bytes = to_pretty_json(&chart, CHART_FILE, correlation_id)?;
    let chart_hash = hash::sha256_hex(&chart_bytes);

    let world_id_hex_owned = world_id.to_hex();
    let being_id_text_owned = being_id.to_base32();
    let mut files = vec![FileRecord {
        path: CHART_FILE.to_owned(),
        sha256: chart_hash.clone(),
        bytes: chart_bytes.len() as u64,
    }];
    files.sort_by(|left, right| left.path.cmp(&right.path));
    let hash_input: Vec<(String, String, u64)> = files
        .iter()
        .map(|file| (file.path.clone(), file.sha256.clone(), file.bytes))
        .collect();
    let content_hash = content_hash_of(FATE_EXPORT_KIND, &world_id_hex_owned, &hash_input);

    let document = FateManifest {
        schema_version: FATE_EXPORT_SCHEMA_VERSION,
        export_kind: FATE_EXPORT_KIND.to_owned(),
        generator_version: fate_engine::ENGINE_VERSION.to_owned(),
        chart_schema_version: fate_engine::CHART_SCHEMA_VERSION,
        world_id: world_id_hex_owned.clone(),
        being_id: being_id_text_owned.clone(),
        content_hash: content_hash.clone(),
        files,
    };
    let manifest_bytes = to_pretty_json(&document, super::manifest::MANIFEST_FILE, correlation_id)?;

    let total_bytes = chart_bytes.len() as u64 + manifest_bytes.len() as u64;
    if chart_bytes.len() as u64 > budget.max_file_bytes || total_bytes > budget.max_total_bytes {
        return Err(reason_error(
            REASON_TOO_LARGE,
            format!(
                "the fate chart of being {} would be {} bytes (chart {} + manifest {}), above the {} / {} budget",
                being_id_text_owned,
                total_bytes,
                chart_bytes.len(),
                manifest_bytes.len(),
                budget.max_file_bytes,
                budget.max_total_bytes
            ),
            correlation_id,
        ));
    }

    let exports_root = world_root.join(EXPORTS_DIR);
    prepare_exports_root(&world_root, &exports_root, correlation_id)?;
    let artifact = exports_root.join(artifact_name(being_id));
    let created = publish(&artifact, &chart_bytes, &manifest_bytes, correlation_id)?;
    verify_artifact(
        &artifact,
        &chart_bytes,
        &manifest_bytes,
        &document,
        correlation_id,
    )?;

    let file_count = document.files.len() as u32;
    Ok(FateExportReport {
        schema_version: FATE_EXPORT_SCHEMA_VERSION,
        export_kind: FATE_EXPORT_KIND.to_owned(),
        world_id: world_id_hex_owned,
        being_id: being_id_text_owned,
        chart_schema_version: fate_engine::CHART_SCHEMA_VERSION,
        generator_version: fate_engine::ENGINE_VERSION.to_owned(),
        directory: artifact.display().to_string(),
        content_hash,
        chart_hash,
        file_count,
        bytes_written: chart_bytes.len().to_string(),
        created,
        source_tick: state.meta.tick.to_string(),
        source_revision: state.meta.revision.to_string(),
        correlation_id: correlation_id.to_owned(),
    })
}

/// Derives the birth input fate-engine is asked to cast.
///
/// See the module docs: a being has no birth record and a world has no geography, so the birth
/// is a deterministic proxy over facts that do not move — the world id, the world seed and the
/// being's id. The world's own `days_per_year` is honoured (a 366-day world gets a leap birth)
/// so the proxy is always a date [`fate_engine::compute_chart`] accepts. The world tick, the
/// revision, the being's name, hunger and energy are deliberately NOT inputs: a natal chart
/// that changed every tick would be neither a chart nor reproducible.
fn derive_birth_input(state: &WorldState, being_id: EntityId) -> fate_engine::BirthInput {
    let mut digest = hash::Sha256::new();
    digest.update(BIRTH_PROXY_DOMAIN);
    digest.update(state.meta.world_id.to_hex().as_bytes());
    digest.update(&state.meta.world_seed.to_be_bytes());
    digest.update(&being_id.raw().to_be_bytes());
    let derived = digest.finish();

    let days_per_year: u16 = match state.meta.clock.days_per_year {
        365 | 366 => state.meta.clock.days_per_year,
        // fate-engine refuses a calendar whose year is neither 365 nor 366 days. A world with
        // an exotic year still gets an exportable chart; the proxy year is then 365 days and
        // `chart.json` records the proxy clock it was cast under, so nothing is hidden.
        _ => 365,
    };

    fate_engine::BirthInput {
        world_id: state.meta.world_id,
        local: LocalDateTime {
            year: proxy_year(
                u32::from_be_bytes([derived[0], derived[1], derived[2], derived[3]]),
                days_per_year,
            ),
            day_of_year: u16::from_be_bytes([derived[4], derived[5]]) % days_per_year,
            hour: derived[6] % 24,
            minute: derived[7] % 60,
            second: u16::from(derived[8] % 60),
            is_epoch_boundary: false,
        },
        clock: WorldClock {
            day_length_ticks: 86_400,
            ticks_per_hour: 3_600,
            days_per_year,
            epoch_name: BIRTH_PROXY_EPOCH.to_owned(),
            epoch_start_tick: Tick::ZERO,
            time_zone_offset_ticks: 0,
        },
        longitude_east_milli: 0,
        latitude_north_milli: 0,
    }
}

/// Picks a civil year of the requested length, deterministically.
///
/// The proxy year is derived from the digest and then walked forward to the next year whose
/// length matches the world's `days_per_year`. The walk terminates: leap years are at most
/// eight years apart in the proleptic Gregorian calendar, and the fallback below covers even a
/// calendar whose rule `fate_engine`'s `astro` module does not share.
fn proxy_year(seed: u32, days_per_year: u16) -> u32 {
    let wanted = u32::from(days_per_year);
    let mut year = 1 + seed % 4096;
    let mut walked = 0u32;
    while fate_engine::civil_year_days(year) != wanted {
        year += 1;
        walked += 1;
        if walked > 8 {
            return if wanted == 366 { 2000 } else { 2001 };
        }
    }
    year
}

/// Makes `<world>/exports` exist, be a real directory, and resolve inside the world directory.
///
/// Reuses CAP-093's [`paths::ensure_artifact_directory`] so a symlinked or file-shaped exports
/// root is refused with the same words a `.wcexport` import would use, then pins the canonical
/// result under the world root so a redirect cannot escape even where the platform's link check
/// misses a reparse point.
fn prepare_exports_root(
    world_root: &Path,
    exports_root: &Path,
    correlation_id: &str,
) -> Result<(), ApiError> {
    match fs::create_dir(exports_root) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => {
            return Err(reason_error(
                REASON_DESTINATION_NOT_WRITABLE,
                format!(
                    "cannot create the exports directory {}: {error}",
                    exports_root.display()
                ),
                correlation_id,
            ));
        }
    }
    paths::ensure_artifact_directory(exports_root)
        .map_err(|audit| super::audit_error(audit, "the exports directory", correlation_id))?;

    let canonical_exports = exports_root.canonicalize().map_err(|error| {
        reason_error(
            REASON_DESTINATION_NOT_WRITABLE,
            format!(
                "cannot resolve the exports directory {}: {error}",
                exports_root.display()
            ),
            correlation_id,
        )
    })?;
    let canonical_world = world_root.canonicalize().map_err(|error| {
        reason_error(
            REASON_DESTINATION_NOT_WRITABLE,
            format!(
                "cannot resolve the world directory {}: {error}",
                world_root.display()
            ),
            correlation_id,
        )
    })?;
    if !canonical_exports.starts_with(&canonical_world) {
        return Err(reason_error(
            REASON_SYMLINK,
            format!(
                "the exports directory {} resolves to {}, which is outside the world directory {}",
                exports_root.display(),
                canonical_exports.display(),
                canonical_world.display()
            ),
            correlation_id,
        ));
    }
    Ok(())
}

/// The directory name of one being's artifact: `fate-<canonical base32>`.
///
/// Built from the parsed id, never from the caller's string, so two spellings of one id map to
/// one directory and no caller-supplied byte reaches the path.
fn artifact_name(being_id: EntityId) -> String {
    format!("{ARTIFACT_PREFIX}{}", being_id.to_base32())
}

/// Writes the artifact, or recognises an identical one already in place.
///
/// Returns whether this call created the directory. A complete artifact with the same bytes is
/// not rewritten; anything else at that path is refused, because the export cannot tell a stale
/// chart the user is keeping from one it may delete.
fn publish(
    artifact: &Path,
    chart_bytes: &[u8],
    manifest_bytes: &[u8],
    correlation_id: &str,
) -> Result<bool, ApiError> {
    match fs::symlink_metadata(artifact) {
        Ok(_) => {
            if artifact_holds(artifact, chart_bytes, manifest_bytes) {
                return Ok(false);
            }
            Err(reason_error(
                REASON_DESTINATION_NOT_WRITABLE,
                format!(
                    "{} already holds a different fate-chart artifact; delete it to re-export",
                    artifact.display()
                ),
                correlation_id,
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            write_artifact(
                artifact,
                &[(CHART_FILE, chart_bytes)],
                manifest_bytes,
                correlation_id,
            )
            .map_err(|error| {
                reason_error(
                    REASON_DESTINATION_NOT_WRITABLE,
                    error.message,
                    correlation_id,
                )
            })?;
            Ok(true)
        }
        Err(error) => Err(reason_error(
            REASON_DESTINATION_NOT_WRITABLE,
            format!("cannot inspect {}: {error}", artifact.display()),
            correlation_id,
        )),
    }
}

/// Whether the directory at `artifact` is byte-identical to the artifact this call would write.
fn artifact_holds(artifact: &Path, chart_bytes: &[u8], manifest_bytes: &[u8]) -> bool {
    let manifest_path = artifact.join(super::manifest::MANIFEST_FILE);
    let chart_path = artifact.join(CHART_FILE);
    match (fs::read(&manifest_path), fs::read(&chart_path)) {
        (Ok(existing_manifest), Ok(existing_chart)) => {
            existing_manifest == manifest_bytes && existing_chart == chart_bytes
        }
        _ => false,
    }
}

/// Re-reads a finished artifact and proves it describes itself.
///
/// This is what makes "no half-written artifact" observable: export reports success only once
/// the directory on disk parses as a fate-chart artifact, its manifest matches the bytes this
/// call computed field for field, and its chart re-hashes to the digest the manifest claims.
fn verify_artifact(
    artifact: &Path,
    chart_bytes: &[u8],
    manifest_bytes: &[u8],
    expected: &FateManifest,
    correlation_id: &str,
) -> Result<(), ApiError> {
    let manifest_path = artifact.join(super::manifest::MANIFEST_FILE);
    let written_manifest = fs::read(&manifest_path).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot re-read the written manifest {}: {error}",
                manifest_path.display()
            ),
            correlation_id,
        )
    })?;
    if written_manifest != manifest_bytes {
        return Err(ApiError::internal(
            format!(
                "the written manifest {} is not the bytes this export computed",
                manifest_path.display()
            ),
            correlation_id,
        ));
    }
    let document: FateManifest = serde_json::from_slice(&written_manifest).map_err(|error| {
        ApiError::internal(
            format!("the written artifact does not validate as a fate-chart export: {error}"),
            correlation_id,
        )
    })?;
    validate_manifest(&document, expected, correlation_id)?;

    let chart_path = artifact.join(CHART_FILE);
    let written_chart = fs::read(&chart_path).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot re-read the written chart {}: {error}",
                chart_path.display()
            ),
            correlation_id,
        )
    })?;
    if written_chart != chart_bytes {
        return Err(ApiError::internal(
            format!(
                "the written chart {} is not the bytes this export computed",
                chart_path.display()
            ),
            correlation_id,
        ));
    }
    let recomputed = hash::sha256_hex(&written_chart);
    if recomputed != expected.files[0].sha256
        || written_chart.len() as u64 != expected.files[0].bytes
    {
        return Err(ApiError::internal(
            format!(
                "the written chart {} re-hashes to {recomputed}, not to the digest its manifest claims",
                chart_path.display()
            ),
            correlation_id,
        ));
    }
    // A chart that does not parse as JSON would still re-hash; parse it so the artifact is known
    // to be readable by its consumer, not merely intact.
    serde_json::from_slice::<serde_json::Value>(&written_chart).map_err(|error| {
        ApiError::internal(
            format!(
                "the written chart {} is not parseable JSON: {error}",
                chart_path.display()
            ),
            correlation_id,
        )
    })?;
    Ok(())
}

/// Checks a re-read manifest against the one this export meant to write and against itself.
fn validate_manifest(
    document: &FateManifest,
    expected: &FateManifest,
    correlation_id: &str,
) -> Result<(), ApiError> {
    let fail = |message: String| ApiError::internal(message, correlation_id);
    if document.schema_version != FATE_EXPORT_SCHEMA_VERSION {
        return Err(fail(format!(
            "the written manifest has schema version {}, not {FATE_EXPORT_SCHEMA_VERSION}",
            document.schema_version
        )));
    }
    if document.export_kind != FATE_EXPORT_KIND {
        return Err(fail(format!(
            "the written manifest has export kind {:?}, not {FATE_EXPORT_KIND:?}",
            document.export_kind
        )));
    }
    if document.chart_schema_version != fate_engine::CHART_SCHEMA_VERSION {
        return Err(fail(format!(
            "the written manifest has chart schema version {}, not {}",
            document.chart_schema_version,
            fate_engine::CHART_SCHEMA_VERSION
        )));
    }
    if document.generator_version != fate_engine::ENGINE_VERSION {
        return Err(fail(format!(
            "the written manifest names generator {:?}, not {:?}",
            document.generator_version,
            fate_engine::ENGINE_VERSION
        )));
    }
    if document.world_id != expected.world_id || document.being_id != expected.being_id {
        return Err(fail(format!(
            "the written manifest names ({}, {}), not ({}, {})",
            document.world_id, document.being_id, expected.world_id, expected.being_id
        )));
    }
    if document.files.len() != 1 || document.files[0].path != CHART_FILE {
        return Err(fail(
            "the written manifest does not list exactly one chart.json payload".to_owned(),
        ));
    }
    if document.content_hash != expected.content_hash {
        return Err(fail(format!(
            "the written manifest has content hash {}, not {}",
            document.content_hash, expected.content_hash
        )));
    }
    let hash_input: Vec<(String, String, u64)> = document
        .files
        .iter()
        .map(|file| (file.path.clone(), file.sha256.clone(), file.bytes))
        .collect();
    let recomputed = content_hash_of(FATE_EXPORT_KIND, &document.world_id, &hash_input);
    if recomputed != document.content_hash {
        return Err(fail(format!(
            "the written manifest's content hash {} does not bind its own files[] ({recomputed})",
            document.content_hash
        )));
    }
    Ok(())
}

/// Serialises a value as the artifact's pretty JSON with a trailing newline.
fn to_pretty_json<T: Serialize>(
    value: &T,
    name: &str,
    correlation_id: &str,
) -> Result<Vec<u8>, ApiError> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|error| {
        ApiError::internal(format!("cannot serialise {name}: {error}"), correlation_id)
    })?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Builds a refusal with a stable reason code in `details.reason`.
fn reason_error(
    reason: &'static str,
    message: impl Into<String>,
    correlation_id: &str,
) -> ApiError {
    debug_assert!(
        FATE_EXPORT_REASONS.contains(&reason),
        "reason {reason:?} is not in the frozen set"
    );
    ApiError::invalid_argument(message, correlation_id).with_details(json!({ "reason": reason }))
}

#[cfg(test)]
mod vocabulary_tests {
    use super::paths::RejectReason;
    use super::*;

    #[test]
    fn the_path_reasons_are_the_cap_093_words_not_new_ones() {
        assert_eq!(REASON_TOO_LARGE, RejectReason::TooLarge.as_str());
        assert_eq!(REASON_PATH_ESCAPE, RejectReason::PathEscape.as_str());
        assert_eq!(REASON_SYMLINK, RejectReason::Symlink.as_str());
        assert_eq!(REASON_CASE_COLLISION, RejectReason::CaseCollision.as_str());
        assert_eq!(REASON_NOT_A_DIRECTORY, RejectReason::NotADirectory.as_str());
    }

    #[test]
    fn the_reason_set_is_closed_and_kebab_case() {
        let mut seen: Vec<&str> = FATE_EXPORT_REASONS.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(
            seen.len(),
            FATE_EXPORT_REASONS.len(),
            "duplicate reason code"
        );
        for reason in FATE_EXPORT_REASONS {
            assert!(
                reason.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "reason {reason:?} is not a lower-kebab code"
            );
        }
    }

    #[test]
    fn the_artifact_name_is_built_from_the_parsed_id() {
        for counter in [1u128, 2, 42, u128::from(u64::MAX)] {
            let id = EntityId::from_parts(EntityKind::Being, counter).expect("a being id");
            let name = artifact_name(id);
            assert_eq!(name, format!("fate-{}", id.to_base32()));
            assert!(name.is_ascii());
            assert!(!name.contains('\\') && !name.contains('/') && !name.contains(':'));
            paths::validate_relative(&name).expect("the artifact name is a safe relative path");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::manifest::MANIFEST_FILE;
    use super::*;

    use world_domain::BasisPoints;
    use world_sim::Being;

    use crate::test_support::{TempDataDir, seed_world_with};

    fn being_id(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("a being id")
    }

    fn a_location() -> EntityId {
        EntityId::from_parts(EntityKind::Location, 1).expect("a location id")
    }

    fn a_being(id: EntityId, alive: bool) -> Being {
        Being {
            id,
            name: format!("being-{}", id.to_base32()),
            location: a_location(),
            hunger: BasisPoints::new(1_000),
            energy: BasisPoints::HUNDRED_PERCENT,
            alive,
        }
    }

    /// Seeds a world whose society holds `beings` (id, alive) and one committed save.
    fn seed(dir: &Path, world_id: WorldId, tick: u64, revision: u64, beings: &[(EntityId, bool)]) {
        seed_world_with(dir, world_id, "fate-export", tick, revision, |world| {
            for (id, alive) in beings {
                world.society.beings.insert(*id, a_being(*id, *alive));
            }
        });
    }

    fn export(
        dir: &Path,
        world_id: WorldId,
        being: EntityId,
    ) -> Result<FateExportReport, ApiError> {
        export_fate_chart(dir, &world_id.to_hex(), &being.to_base32(), "corr-test")
    }

    fn reason_of(error: &ApiError) -> &str {
        error
            .details
            .as_ref()
            .and_then(|details| details.get("reason"))
            .and_then(serde_json::Value::as_str)
            .expect("a refusal must carry details.reason")
    }

    fn fixture(label: &str) -> (TempDataDir, WorldId, EntityId) {
        let scratch = TempDataDir::new(label);
        let world_id = WorldId::from_bytes([0x33; 16]);
        let being = being_id(7);
        seed(scratch.path(), world_id, 5, 1, &[(being, true)]);
        (scratch, world_id, being)
    }

    /// The required guard: the same facts export to the same bytes, twice, from scratch.
    #[test]
    fn exporting_twice_produces_byte_identical_artifacts() {
        let (scratch, world_id, being) = fixture("fate-determinism");

        let first = export(scratch.path(), world_id, being).expect("first export");
        let directory = PathBuf::from(&first.directory);
        let chart_first = fs::read(directory.join(CHART_FILE)).expect("read chart.json");
        let manifest_first = fs::read(directory.join(MANIFEST_FILE)).expect("read manifest");

        fs::remove_dir_all(&directory).expect("delete the first artifact");
        let second = export(scratch.path(), world_id, being).expect("second export");
        let second_directory = PathBuf::from(&second.directory);
        let chart_second = fs::read(second_directory.join(CHART_FILE)).expect("read chart.json");
        let manifest_second =
            fs::read(second_directory.join(MANIFEST_FILE)).expect("read manifest");

        println!(
            "first  chart.json sha256={} manifest.json sha256={} content_hash={}",
            hash::sha256_hex(&chart_first),
            hash::sha256_hex(&manifest_first),
            first.content_hash
        );
        println!(
            "second chart.json sha256={} manifest.json sha256={} content_hash={}",
            hash::sha256_hex(&chart_second),
            hash::sha256_hex(&manifest_second),
            second.content_hash
        );

        assert_eq!(chart_first, chart_second, "chart.json must be identical");
        assert_eq!(
            manifest_first, manifest_second,
            "manifest.json must be identical"
        );
        assert_eq!(first.content_hash, second.content_hash);
        assert_eq!(first.chart_hash, second.chart_hash);
        assert!(
            first.created && second.created,
            "both exports wrote the artifact"
        );
    }

    #[test]
    fn re_exporting_over_a_complete_artifact_is_an_idempotent_no_op() {
        let (scratch, world_id, being) = fixture("fate-idempotent");
        let first = export(scratch.path(), world_id, being).expect("first export");
        let directory = PathBuf::from(&first.directory);
        let manifest_before = fs::read(directory.join(MANIFEST_FILE)).expect("read manifest");

        let second = export(scratch.path(), world_id, being).expect("re-export");
        assert!(first.created, "the first call creates the artifact");
        assert!(!second.created, "the second call recognises the artifact");
        assert_eq!(first.directory, second.directory);
        assert_eq!(first.content_hash, second.content_hash);
        assert_eq!(
            manifest_before,
            fs::read(directory.join(MANIFEST_FILE)).expect("read manifest"),
            "an idempotent re-export must not rewrite the manifest"
        );
    }

    #[test]
    fn the_chart_does_not_change_when_the_world_ticks() {
        let being = being_id(11);
        let world_id = WorldId::from_bytes([0x44; 16]);

        let early = TempDataDir::new("fate-tick-early");
        seed(early.path(), world_id, 5, 1, &[(being, true)]);
        let early_report = export(early.path(), world_id, being).expect("export at tick 5");
        let early_chart =
            fs::read(PathBuf::from(&early_report.directory).join(CHART_FILE)).expect("read chart");

        let late = TempDataDir::new("fate-tick-late");
        seed(late.path(), world_id, 900, 77, &[(being, true)]);
        let late_report = export(late.path(), world_id, being).expect("export at tick 900");
        let late_chart =
            fs::read(PathBuf::from(&late_report.directory).join(CHART_FILE)).expect("read chart");

        assert_eq!(
            early_chart, late_chart,
            "a natal chart must not depend on the tick it is exported at"
        );
        assert_eq!(early_report.content_hash, late_report.content_hash);
        assert_ne!(
            early_report.source_tick, late_report.source_tick,
            "the report still names which tick it read, so the invariance is provable"
        );
    }

    #[test]
    fn path_escape_attempts_are_refused_with_the_frozen_reason() {
        let (scratch, world_id, _being) = fixture("fate-escapes");
        let escapes = [
            "..",
            "../../../etc",
            "C:\\Windows\\System32",
            "\\\\server\\share\\fate",
            "D:\\evil",
            "fate-../../etc",
            "/absolute/etc",
            "....//....//etc",
        ];
        for attempt in escapes {
            let outcome =
                export_fate_chart(scratch.path(), &world_id.to_hex(), attempt, "corr-escape");
            let error = outcome.expect_err(&format!("{attempt:?} must be refused"));
            assert_eq!(
                error.code.as_str(),
                "INVALID_ARGUMENT",
                "{attempt:?} must be an argument refusal"
            );
            assert_eq!(
                reason_of(&error),
                REASON_PATH_ESCAPE,
                "{attempt:?} must report the frozen path-escape reason, got {:?}",
                reason_of(&error)
            );
            println!(
                "escape {attempt:?} refused: code={} reason={}",
                error.code.as_str(),
                reason_of(&error)
            );
        }

        let exports_root = crate::catalog::world_paths(scratch.path(), world_id)
            .root()
            .join(EXPORTS_DIR);
        if exports_root.is_dir() {
            let entries: Vec<_> = fs::read_dir(&exports_root)
                .expect("read the exports root")
                .collect();
            assert!(
                entries.is_empty(),
                "a refused export must not create anything: {entries:?}"
            );
        }
    }

    #[test]
    fn an_unknown_world_is_refused() {
        let scratch = TempDataDir::new("fate-no-world");
        let world_id = WorldId::from_bytes([0x55; 16]);
        let error = export(scratch.path(), world_id, being_id(1))
            .expect_err("a world that was never seeded has no chart");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_WORLD_NOT_FOUND);
        assert!(
            !crate::catalog::world_paths(scratch.path(), world_id)
                .root()
                .exists(),
            "a failed lookup must not materialise a world directory"
        );
    }

    #[test]
    fn a_world_id_that_is_not_a_world_id_is_refused_as_world_not_found() {
        let scratch = TempDataDir::new("fate-bad-world-id");
        let error = export_fate_chart(
            scratch.path(),
            "not-a-world-id",
            &being_id(1).to_base32(),
            "corr",
        )
        .expect_err("a malformed world id cannot name a world");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_WORLD_NOT_FOUND);
    }

    #[test]
    fn an_unknown_being_is_refused() {
        let (scratch, world_id, _being) = fixture("fate-no-being");
        let error = export(scratch.path(), world_id, being_id(9_999)).expect_err("no such being");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_BEING_NOT_FOUND);

        let malformed =
            export_fate_chart(scratch.path(), &world_id.to_hex(), "NOT-A-BEING-ID", "corr")
                .expect_err("a malformed being id is not a being");
        assert_eq!(reason_of(&malformed), REASON_BEING_NOT_FOUND);
    }

    #[test]
    fn a_dead_being_is_refused() {
        let scratch = TempDataDir::new("fate-dead");
        let world_id = WorldId::from_bytes([0x66; 16]);
        let dead = being_id(3);
        seed(scratch.path(), world_id, 12, 4, &[(dead, false)]);

        let error = export(scratch.path(), world_id, dead).expect_err("a corpse has no chart");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_BEING_NOT_ALIVE);
        println!(
            "dead being refused: code={} reason={} message={}",
            error.code.as_str(),
            reason_of(&error),
            error.message
        );
    }

    #[test]
    fn an_oversized_chart_is_refused_by_the_budget() {
        let (scratch, world_id, being) = fixture("fate-too-large");
        let error = export_fate_chart_with_budget(
            scratch.path(),
            &world_id.to_hex(),
            &being.to_base32(),
            "corr",
            Budget {
                max_file_bytes: 8,
                max_total_bytes: u64::MAX,
            },
        )
        .expect_err("an 8-byte budget cannot hold a chart");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_TOO_LARGE);

        let total = export_fate_chart_with_budget(
            scratch.path(),
            &world_id.to_hex(),
            &being.to_base32(),
            "corr",
            Budget {
                max_file_bytes: u64::MAX,
                max_total_bytes: 8,
            },
        )
        .expect_err("an 8-byte total budget cannot hold a chart");
        assert_eq!(reason_of(&total), REASON_TOO_LARGE);

        let artifact = crate::catalog::world_paths(scratch.path(), world_id)
            .root()
            .join(EXPORTS_DIR)
            .join(artifact_name(being));
        assert!(
            !artifact.exists(),
            "a refused export must leave no artifact behind"
        );
    }

    #[test]
    fn an_exports_root_that_is_a_file_is_refused() {
        let (scratch, world_id, being) = fixture("fate-exports-file");
        let world_root = crate::catalog::world_paths(scratch.path(), world_id)
            .root()
            .to_path_buf();
        fs::write(world_root.join(EXPORTS_DIR), b"not a directory")
            .expect("occupy the exports root");

        let error =
            export(scratch.path(), world_id, being).expect_err("a file is not an exports root");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_NOT_A_DIRECTORY);
    }

    #[test]
    fn a_destination_occupied_by_a_foreign_artifact_is_refused() {
        let (scratch, world_id, being) = fixture("fate-occupied");
        let first = export(scratch.path(), world_id, being).expect("first export");
        let directory = PathBuf::from(&first.directory);
        fs::write(directory.join(CHART_FILE), b"{\"tampered\": true}\n").expect("tamper the chart");

        let error = export(scratch.path(), world_id, being)
            .expect_err("a different artifact is not overwritten");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        assert_eq!(reason_of(&error), REASON_DESTINATION_NOT_WRITABLE);
        assert_eq!(
            fs::read(directory.join(CHART_FILE)).expect("read the tampered chart"),
            b"{\"tampered\": true}\n",
            "the refusal must leave the existing artifact exactly as it was"
        );
    }

    #[test]
    fn the_written_artifact_names_every_field_fate_engine_computed() {
        let (scratch, world_id, being) = fixture("fate-manifest");
        let report = export(scratch.path(), world_id, being).expect("export");
        let directory = PathBuf::from(&report.directory);

        assert_eq!(report.being_id, being.to_base32());
        assert_eq!(report.world_id, world_id.to_hex());
        assert_eq!(report.file_count, 1);
        assert_eq!(report.export_kind, FATE_EXPORT_KIND);
        assert_eq!(report.generator_version, fate_engine::ENGINE_VERSION);
        assert_eq!(
            report.chart_schema_version,
            fate_engine::CHART_SCHEMA_VERSION
        );
        assert_eq!(
            directory.file_name().and_then(|name| name.to_str()),
            Some(artifact_name(being).as_str())
        );

        let manifest_text =
            fs::read_to_string(directory.join(MANIFEST_FILE)).expect("read manifest.json");
        for forbidden in ["exported_at", "timestamp", "generated_at", "tick"] {
            assert!(
                !manifest_text.contains(forbidden),
                "manifest.json must not carry {forbidden:?}: {manifest_text}"
            );
        }
        let document: FateManifest =
            serde_json::from_str(&manifest_text).expect("manifest.json parses");
        assert_eq!(document.files.len(), 1);
        assert_eq!(document.files[0].path, CHART_FILE);
        assert_eq!(document.files[0].sha256, report.chart_hash);
        assert_eq!(document.content_hash, report.content_hash);

        let chart_text = fs::read_to_string(directory.join(CHART_FILE)).expect("read chart.json");
        let chart: serde_json::Value =
            serde_json::from_str(&chart_text).expect("chart.json parses");
        for field in ["input", "bazi", "ziwei"] {
            assert!(
                chart.get(field).is_some(),
                "chart.json must keep the {field} block fate-engine produced"
            );
        }
        for field in [
            "year_pillar",
            "month_pillar",
            "day_pillar",
            "hour_pillar",
            "element_counts",
        ] {
            assert!(
                chart["bazi"].get(field).is_some(),
                "chart.json must keep bazi.{field}"
            );
        }
        let ziwei = &chart["ziwei"];
        assert_eq!(
            ziwei["palaces"].as_array().map(Vec::len),
            Some(fate_engine::PALACE_COUNT)
        );
        assert!(ziwei.get("body_palace").is_some());
        assert!(
            ziwei["palaces"][0]["stars"]
                .as_array()
                .is_some_and(|stars| !stars.is_empty()),
            "the twelve palaces must carry their main stars"
        );

        println!(
            "artifact {} files={} chart_bytes={} manifest_bytes={}",
            directory.display(),
            report.file_count,
            chart_text.len(),
            manifest_text.len()
        );
    }

    #[test]
    fn a_lowercase_being_id_lands_in_the_same_canonical_directory() {
        let (scratch, world_id, being) = fixture("fate-case");
        let canonical = export(scratch.path(), world_id, being).expect("canonical export");
        let lowercase = export_fate_chart(
            scratch.path(),
            &world_id.to_hex(),
            &being.to_base32().to_lowercase(),
            "corr",
        )
        .expect("a lowercase id is the same id");
        assert_eq!(canonical.directory, lowercase.directory);
        assert!(
            !lowercase.created,
            "the canonical artifact was already there"
        );
        assert_eq!(canonical.being_id, lowercase.being_id);
    }

    #[test]
    fn a_tampered_artifact_fails_its_own_verification() {
        let (scratch, world_id, being) = fixture("fate-verify");
        let report = export(scratch.path(), world_id, being).expect("export");
        let directory = PathBuf::from(&report.directory);

        let chart_text = fs::read(directory.join(CHART_FILE)).expect("read chart.json");
        let manifest_text = fs::read(directory.join(MANIFEST_FILE)).expect("read manifest");
        let document: FateManifest =
            serde_json::from_slice(&manifest_text).expect("manifest parses");

        let mut tampered = chart_text;
        tampered.push(b' ');
        let error = verify_artifact(&directory, &tampered, &manifest_text, &document, "corr")
            .expect_err("bytes that are not the computed bytes must fail");
        assert_eq!(error.code.as_str(), "INTERNAL");
        println!(
            "tampered artifact refused: code={} message={}",
            error.code.as_str(),
            error.message
        );
    }

    #[test]
    fn a_manifest_that_lies_about_its_files_is_refused() {
        let (scratch, world_id, being) = fixture("fate-manifest-tamper");
        let report = export(scratch.path(), world_id, being).expect("export");
        let directory = PathBuf::from(&report.directory);

        let manifest_text = fs::read(directory.join(MANIFEST_FILE)).expect("read manifest");
        let mut document: FateManifest =
            serde_json::from_slice(&manifest_text).expect("manifest parses");
        // A manifest whose recorded length cannot be its own file's length is not a manifest.
        document.files[0].bytes += 1;
        let error = validate_manifest(&document, &document, "corr")
            .expect_err("a manifest must bind its own files[]");
        assert_eq!(error.code.as_str(), "INTERNAL");
    }

    #[test]
    fn the_proxy_birth_respects_the_world_year_length_and_is_stable() {
        let derive = |days_per_year: u16, seed: [u8; 8]| -> (u64, u64, u64) {
            let world_id = WorldId::from_bytes([0x77; 16]);
            let scratch = TempDataDir::new("fate-proxy");
            let being = being_id(21);
            seed_world_with(scratch.path(), world_id, "fate-proxy", 5, 1, |world| {
                world.meta.world_seed = u64::from_be_bytes(seed);
                world.meta.clock.days_per_year = days_per_year;
                world.society.beings.insert(being, a_being(being, true));
            });
            let report = export_fate_chart(
                scratch.path(),
                &world_id.to_hex(),
                &being.to_base32(),
                "corr",
            )
            .expect("export a proxy birth");
            let text = fs::read_to_string(PathBuf::from(&report.directory).join(CHART_FILE))
                .expect("read chart.json");
            let chart: serde_json::Value = serde_json::from_str(&text).expect("chart parses");
            (
                chart["input"]["local"]["year"].as_u64().expect("year"),
                chart["input"]["local"]["day_of_year"]
                    .as_u64()
                    .expect("day of year"),
                chart["input"]["clock"]["days_per_year"]
                    .as_u64()
                    .expect("days per year"),
            )
        };

        let (year_365, day_365, written_365) = derive(365, [1, 2, 3, 4, 5, 6, 7, 8]);
        let (year_366, day_366, written_366) = derive(366, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(written_365, 365);
        assert_eq!(written_366, 366);
        assert_eq!(
            fate_engine::civil_year_days(u32::try_from(year_365).expect("year fits")),
            365,
            "a 365-day world must get a common-year proxy birth"
        );
        assert_eq!(
            fate_engine::civil_year_days(u32::try_from(year_366).expect("year fits")),
            366,
            "a 366-day world must get a leap-year proxy birth"
        );
        assert!(day_365 < 365 && day_366 < 366);

        // Same facts, same proxy: the derivation has no hidden input.
        let again = derive(365, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!((year_365, day_365, written_365), again);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_at_the_exports_root_cannot_redirect_the_export() {
        let (scratch, world_id, being) = fixture("fate-junction");
        let world_root = crate::catalog::world_paths(scratch.path(), world_id)
            .root()
            .to_path_buf();
        let exports_root = world_root.join(EXPORTS_DIR);
        let outside = scratch.path().join("outside-exports");
        fs::create_dir_all(&outside).expect("create the outside directory");

        let created = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&exports_root)
            .arg(&outside)
            .output();
        if !matches!(&created, Ok(output) if output.status.success()) {
            eprintln!(
                "UNAVAILABLE: could not create a junction in {:?}: {created:?}",
                scratch.path()
            );
            return;
        }

        let error = export(scratch.path(), world_id, being)
            .expect_err("a redirected exports root must be refused");
        assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
        let reason = reason_of(&error);
        assert!(
            reason == REASON_SYMLINK || reason == REASON_PATH_ESCAPE,
            "expected symlink or path-escape, got {reason:?}"
        );
        println!(
            "junction exports root refused: code={} reason={}",
            error.code.as_str(),
            reason
        );
        let leaked: Vec<_> = fs::read_dir(&outside)
            .expect("read the outside directory")
            .collect();
        assert!(
            leaked.is_empty(),
            "a refused export must not write through a junction: {leaked:?}"
        );
    }

    /// The report is what the host logs; it must name the artifact it wrote, never a guess.
    #[test]
    fn the_report_carries_the_digests_a_log_line_needs() {
        let (scratch, world_id, being) = fixture("fate-report");
        let report = export(scratch.path(), world_id, being).expect("export");
        let directory = PathBuf::from(&report.directory);
        let chart_path = directory.join(CHART_FILE);

        assert_eq!(
            report.chart_hash,
            hash::sha256_hex(&fs::read(&chart_path).expect("read chart.json"))
        );
        assert_eq!(
            report.bytes_written,
            fs::metadata(&chart_path)
                .expect("stat chart.json")
                .len()
                .to_string()
        );
        assert_eq!(report.correlation_id, "corr-test");
        assert_eq!(report.content_hash.len(), 64);
        assert_eq!(report.chart_hash.len(), 64);
    }
}
