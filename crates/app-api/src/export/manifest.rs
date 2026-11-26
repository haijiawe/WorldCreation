//! The `manifest.json` of a `.wcexport/` artifact: shape, writing, and strict parsing.
//!
//! # Frozen shape (JOB-0013 §4.1)
//!
//! The field order below *is* the on-disk order: `schema_version`, `export_kind`,
//! `exported_by`, `exported_at_tick`, `world_id`, `snapshot`, `content_dataset_version`,
//! `content_hash`, `files`. `manifest.json` is the artifact's only entry point, so the import
//! side deserialises it with `deny_unknown_fields` and validates every field before opening a
//! single payload file. A manifest that does not describe this exact artifact format is
//! rejected rather than partially honoured.
//!
//! # `content_hash`
//!
//! The contract freezes `content_hash` as a 64-hex field but does not define its input, so
//! this module defines it — deterministically — as the SHA-256 of this canonical text:
//!
//! ```text
//! wcexport/1
//! <export_kind>
//! <world_id>
//! <path>\t<sha256>\t<bytes>
//! …            (one line per files[] entry, sorted by path)
//! ```
//!
//! Tabs and newlines cannot appear in a [`crate::export::paths`]-validated path (control
//! characters are rejected), so the encoding is unambiguous. Sorting makes the digest
//! independent of `files[]` order, and every bound field is itself validated, so two manifests
//! with the same `content_hash` describe the same payload set.
//!
//! # `exported_at_tick`
//!
//! This is the *world* tick, carried as a decimal string, or `null` when there is no world to
//! describe. It is deliberately not a wall-clock stamp: a wall clock would make the same
//! world export byte-differently on every run, which the round-trip tests treat as a defect.

use serde::{Deserialize, Serialize};

use super::hash::sha256_hex;
use super::paths::{self, Rejection};

/// File name of the manifest, relative to the artifact root.
pub(crate) const MANIFEST_FILE: &str = "manifest.json";
/// File name of the human-readable (non-authoritative) world JSON.
pub(crate) const WORLD_JSON: &str = "world.json";
/// File name of the authoritative snapshot container.
pub(crate) const WORLD_SNAPSHOT: &str = "world.wcsnap";
/// The only manifest schema version this build writes and reads.
pub(crate) const MANIFEST_SCHEMA_VERSION: u32 = 1;
/// The only content dataset version this build writes and reads.
pub(crate) const CONTENT_DATASET_VERSION: u32 = 1;
/// Export kind of a full world artifact.
pub(crate) const EXPORT_KIND_WORLD: &str = "world";
/// Every export kind §4.1 allows a manifest to declare.
pub(crate) const EXPORT_KINDS: [&str; 4] = ["world", "character", "chart", "world_with_assets"];
/// Prefix of the canonical text [`Manifest::compute_content_hash`] hashes.
const CONTENT_HASH_PREFIX: &str = "wcexport/1";

/// Why a manifest was refused.
///
/// Path-safety and size violations keep their frozen §4.2 reason so the caller can put it in
/// `details.reason`; every other violation is a plain message. Keeping the two apart is what
/// stops the closed reason set from growing a catch-all entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ManifestError {
    /// A structural or frozen-field violation.
    Invalid(String),
    /// A §4.2 path-safety or size violation with its frozen reason.
    Rejected(Rejection),
}

impl ManifestError {
    /// The human-readable explanation, reason or not.
    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Invalid(message) => message,
            Self::Rejected(rejection) => &rejection.message,
        }
    }
}

impl From<Rejection> for ManifestError {
    fn from(rejection: Rejection) -> Self {
        Self::Rejected(rejection)
    }
}

/// `snapshot` block: describes the authoritative container file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SnapshotBlock {
    /// Artifact-relative path of the container; exactly [`WORLD_SNAPSHOT`] today.
    pub path: String,
    /// Payload hash recorded in the container header, 64 lowercase hex digits.
    pub payload_hash: String,
    /// Payload length recorded in the container header, in bytes.
    pub payload_len: u64,
    /// Snapshot schema version recorded in the container header.
    pub schema_version: u32,
}

/// One `files[]` entry: a payload file, its digest, and its length.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileRecord {
    /// Artifact-relative path with `/` separators.
    pub path: String,
    /// SHA-256 of the file's bytes, 64 lowercase hex digits.
    pub sha256: String,
    /// Exact byte length of the file.
    pub bytes: u64,
}

/// The complete `manifest.json` document, in frozen field order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    /// Manifest schema version; [`MANIFEST_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// One of [`EXPORT_KINDS`].
    pub export_kind: String,
    /// Producing application version, free-form but non-empty.
    pub exported_by: String,
    /// World tick at export time as a decimal string, or `null` for no world.
    pub exported_at_tick: Option<String>,
    /// World identifier, 32 lowercase hex digits.
    pub world_id: String,
    /// Authoritative container description.
    pub snapshot: SnapshotBlock,
    /// Content dataset version; [`CONTENT_DATASET_VERSION`].
    pub content_dataset_version: u32,
    /// Digest binding this manifest to its payload set (see module docs).
    pub content_hash: String,
    /// Every payload file except `manifest.json`, sorted by path.
    pub files: Vec<FileRecord>,
}

impl Manifest {
    /// Serialises the manifest to pretty JSON with a trailing newline.
    ///
    /// # Errors
    ///
    /// Serialisation of these plain fields cannot fail in practice; the error is surfaced
    /// instead of unwrapped so a malformed value can never abort the process.
    pub(crate) fn to_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// Recomputes the canonical content hash for `export_kind`, `world_id`, `files`.
    pub(crate) fn compute_content_hash(
        export_kind: &str,
        world_id: &str,
        files: &[FileRecord],
    ) -> String {
        let mut ordered: Vec<&FileRecord> = files.iter().collect();
        ordered.sort_by(|left, right| left.path.cmp(&right.path));

        let mut text = String::new();
        text.push_str(CONTENT_HASH_PREFIX);
        text.push('\n');
        text.push_str(export_kind);
        text.push('\n');
        text.push_str(world_id);
        text.push('\n');
        for file in ordered {
            text.push_str(&file.path);
            text.push('\t');
            text.push_str(&file.sha256);
            text.push('\t');
            text.push_str(&file.bytes.to_string());
            text.push('\n');
        }
        sha256_hex(text.as_bytes())
    }

    /// The content hash this manifest's payload set implies.
    pub(crate) fn expected_content_hash(&self) -> String {
        Self::compute_content_hash(&self.export_kind, &self.world_id, &self.files)
    }

    /// Parses and fully validates a manifest document.
    ///
    /// # Errors
    ///
    /// A [`ManifestError`] naming the first violated rule.
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, ManifestError> {
        let manifest: Self = serde_json::from_slice(bytes).map_err(|error| {
            ManifestError::Invalid(format!(
                "manifest.json is not a valid export manifest: {error}"
            ))
        })?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Validates a parsed manifest against §4.1 and §4.2 without touching the filesystem.
    ///
    /// # Errors
    ///
    /// The first violated rule, as a required field error, a frozen path-safety reason, or a
    /// size-budget violation.
    pub(crate) fn validate(&self) -> Result<(), ManifestError> {
        let invalid = |message: String| ManifestError::Invalid(message);

        if self.schema_version != MANIFEST_SCHEMA_VERSION {
            return Err(invalid(format!(
                "schema_version {} is not supported (expected {MANIFEST_SCHEMA_VERSION})",
                self.schema_version
            )));
        }
        if !EXPORT_KINDS.contains(&self.export_kind.as_str()) {
            return Err(invalid(format!(
                "export_kind {:?} is not one of {:?}",
                self.export_kind, EXPORT_KINDS
            )));
        }
        if self.exported_by.trim().is_empty() {
            return Err(invalid("exported_by is empty".to_owned()));
        }
        if let Some(tick) = &self.exported_at_tick
            && !is_decimal(tick)
        {
            return Err(invalid(format!(
                "exported_at_tick {tick:?} is not a decimal world tick"
            )));
        }
        if !is_lower_hex(&self.world_id, 32) {
            return Err(invalid(format!(
                "world_id {:?} is not 32 lowercase hex digits",
                self.world_id
            )));
        }
        if self.snapshot.path != WORLD_SNAPSHOT {
            return Err(invalid(format!(
                "snapshot.path {:?} is not {WORLD_SNAPSHOT:?}",
                self.snapshot.path
            )));
        }
        if !is_lower_hex(&self.snapshot.payload_hash, 64) {
            return Err(invalid(
                "snapshot.payload_hash is not 64 lowercase hex digits".to_owned(),
            ));
        }
        if self.content_dataset_version != CONTENT_DATASET_VERSION {
            return Err(invalid(format!(
                "content_dataset_version {} is not supported (expected {CONTENT_DATASET_VERSION})",
                self.content_dataset_version
            )));
        }
        if !is_lower_hex(&self.content_hash, 64) {
            return Err(invalid(
                "content_hash is not 64 lowercase hex digits".to_owned(),
            ));
        }
        if self.files.is_empty() {
            return Err(invalid("files[] is empty".to_owned()));
        }

        let mut seen: Vec<&str> = Vec::with_capacity(self.files.len());
        let mut total: u64 = 0;
        for file in &self.files {
            if file.path == MANIFEST_FILE {
                return Err(invalid(
                    "files[] must not list manifest.json itself (it is the entry point)".to_owned(),
                ));
            }
            paths::validate_relative(&file.path)?;
            if !is_lower_hex(&file.sha256, 64) {
                return Err(invalid(format!(
                    "files[] entry {:?} has a sha256 that is not 64 lowercase hex digits",
                    file.path
                )));
            }
            if seen.contains(&file.path.as_str()) {
                return Err(invalid(format!(
                    "files[] lists {:?} more than once",
                    file.path
                )));
            }
            seen.push(&file.path);

            paths::check_file_size(&file.path, file.bytes)?;
            total = total.saturating_add(file.bytes);
        }
        paths::check_total_size(total)?;
        paths::check_case_collisions(self.files.iter().map(|file| file.path.as_str()))?;

        if !self.files.iter().any(|file| file.path == WORLD_SNAPSHOT) {
            return Err(invalid(format!(
                "files[] does not cover {WORLD_SNAPSHOT:?}, the authoritative payload"
            )));
        }

        let expected = self.expected_content_hash();
        if expected != self.content_hash {
            return Err(invalid(format!(
                "content_hash {} does not match the files[] set (expected {expected})",
                self.content_hash
            )));
        }
        Ok(())
    }
}

/// True when `text` is a non-empty run of ASCII digits that fits a `u64`.
fn is_decimal(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && text.parse::<u64>().is_ok()
}

/// True when `text` is exactly `width` lowercase ASCII hex digits.
pub(crate) fn is_lower_hex(text: &str, width: usize) -> bool {
    text.len() == width
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::paths::RejectReason;

    fn file(path: &str, sha: &str, bytes: u64) -> FileRecord {
        FileRecord {
            path: path.to_owned(),
            sha256: sha.to_owned(),
            bytes,
        }
    }

    fn sample() -> Manifest {
        let zero = "0".repeat(64);
        let files = vec![file(WORLD_SNAPSHOT, &zero, 55), file(WORLD_JSON, &zero, 2)];
        let world_id = "ab".repeat(16);
        let content_hash = Manifest::compute_content_hash(EXPORT_KIND_WORLD, &world_id, &files);
        Manifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            export_kind: EXPORT_KIND_WORLD.to_owned(),
            exported_by: "test".to_owned(),
            exported_at_tick: Some("42".to_owned()),
            world_id,
            snapshot: SnapshotBlock {
                path: WORLD_SNAPSHOT.to_owned(),
                payload_hash: zero,
                payload_len: 0,
                schema_version: 3,
            },
            content_dataset_version: CONTENT_DATASET_VERSION,
            content_hash,
            files,
        }
    }

    /// Recomputes the content hash after a `files[]` edit, so a test reaches the rule it is
    /// aimed at instead of always tripping the content-hash binding.
    fn reseal(manifest: &mut Manifest) {
        manifest.content_hash = manifest.expected_content_hash();
    }

    #[test]
    fn manifest_round_trips_through_its_own_json() {
        let manifest = sample();
        let bytes = manifest.to_bytes().expect("serialise");
        assert_eq!(Manifest::parse(&bytes).expect("parse"), manifest);
        assert!(bytes.ends_with(b"\n"));
    }

    #[test]
    fn content_hash_is_order_independent_and_binds_every_field() {
        let manifest = sample();
        let mut reversed = manifest.clone();
        reversed.files.reverse();
        assert_eq!(
            manifest.expected_content_hash(),
            reversed.expected_content_hash()
        );

        assert_ne!(
            manifest.expected_content_hash(),
            Manifest::compute_content_hash("character", &manifest.world_id, &manifest.files)
        );
        assert_ne!(
            manifest.expected_content_hash(),
            Manifest::compute_content_hash(EXPORT_KIND_WORLD, &"cd".repeat(16), &manifest.files)
        );
    }

    #[test]
    fn unknown_manifest_fields_are_rejected() {
        let manifest = sample();
        let text = String::from_utf8(manifest.to_bytes().expect("serialise")).expect("utf8");
        let tampered = text.replacen('{', "{\n  \"surprise\": true,", 1);
        let error = Manifest::parse(tampered.as_bytes()).expect_err("unknown field accepted");
        assert!(error.message().contains("surprise"), "error: {error:?}");
    }

    #[test]
    fn frozen_fields_are_each_validated() {
        let good = sample();

        let mut wrong_schema = good.clone();
        wrong_schema.schema_version = 2;
        assert!(wrong_schema.validate().is_err());

        let mut wrong_kind = good.clone();
        wrong_kind.export_kind = "save".to_owned();
        assert!(wrong_kind.validate().is_err());

        let mut wall_clock = good.clone();
        wall_clock.exported_at_tick = Some("2026-11-16T21:00:00Z".to_owned());
        assert!(wall_clock.validate().is_err());

        let mut uppercase_world = good.clone();
        uppercase_world.world_id = "AB".repeat(16);
        assert!(uppercase_world.validate().is_err());

        let mut wrong_snapshot_path = good.clone();
        wrong_snapshot_path.snapshot.path = "snapshot.wcsnap".to_owned();
        assert!(wrong_snapshot_path.validate().is_err());

        let mut no_snapshot = good.clone();
        no_snapshot.files = vec![file(WORLD_JSON, &"0".repeat(64), 2)];
        reseal(&mut no_snapshot);
        let error = no_snapshot
            .validate()
            .expect_err("missing world.wcsnap accepted");
        assert!(error.message().contains(WORLD_SNAPSHOT), "error: {error:?}");

        let mut self_listing = good.clone();
        self_listing
            .files
            .push(file(MANIFEST_FILE, &"0".repeat(64), 1));
        reseal(&mut self_listing);
        assert!(self_listing.validate().is_err());

        let mut duplicate = good.clone();
        duplicate.files.push(duplicate.files[0].clone());
        reseal(&mut duplicate);
        assert!(duplicate.validate().is_err());
    }

    /// A stale `content_hash` must be caught even when every listed digest looks plausible:
    /// this is the binding that makes `files[]` a promise rather than a comment.
    #[test]
    fn content_hash_mismatch_is_rejected() {
        let mut manifest = sample();
        manifest.files[0].bytes += 1;
        let error = manifest
            .validate()
            .expect_err("stale content_hash accepted");
        assert!(error.message().contains("content_hash"), "error: {error:?}");
    }

    #[test]
    fn path_escape_and_case_collision_keep_their_frozen_reasons() {
        let mut escape = sample();
        escape
            .files
            .push(file("../outside.json", &"0".repeat(64), 1));
        reseal(&mut escape);
        match escape.validate().expect_err("escape accepted") {
            ManifestError::Rejected(rejection) => {
                assert_eq!(rejection.reason, RejectReason::PathEscape)
            }
            other => panic!("expected a path-escape rejection, got {other:?}"),
        }

        let mut colliding = sample();
        colliding.files.push(file("World.json", &"0".repeat(64), 1));
        reseal(&mut colliding);
        match colliding.validate().expect_err("case collision accepted") {
            ManifestError::Rejected(rejection) => {
                assert_eq!(rejection.reason, RejectReason::CaseCollision);
                assert!(rejection.message.contains("differ only by case"));
            }
            other => panic!("expected a case-collision rejection, got {other:?}"),
        }
    }

    #[test]
    fn declared_sizes_are_budgeted_at_parse_time() {
        let mut oversized = sample();
        oversized.files.push(file(
            "chart/huge.json",
            &"0".repeat(64),
            paths::MAX_FILE_BYTES + 1,
        ));
        reseal(&mut oversized);
        match oversized.validate().expect_err("oversized file accepted") {
            ManifestError::Rejected(rejection) => {
                assert_eq!(rejection.reason, RejectReason::TooLarge)
            }
            other => panic!("expected a too-large rejection, got {other:?}"),
        }

        // Total budget: five files at the per-file limit exceed 2 GiB in aggregate while each
        // one stays individually legal.
        let mut bloated = sample();
        let per_file = paths::MAX_FILE_BYTES;
        let count = paths::MAX_TOTAL_BYTES / per_file + 1;
        for index in 0..count {
            bloated.files.push(file(
                &format!("assets/blob-{index}.bin"),
                &"0".repeat(64),
                per_file,
            ));
        }
        reseal(&mut bloated);
        match bloated.validate().expect_err("oversized total accepted") {
            ManifestError::Rejected(rejection) => {
                assert_eq!(rejection.reason, RejectReason::TooLarge)
            }
            other => panic!("expected a too-large rejection, got {other:?}"),
        }
    }
}
