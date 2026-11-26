//! The card artifact on disk: one payload document plus a `manifest.json` that binds it.
//!
//! A card directory is a *closed* artifact. It holds exactly two files, and the manifest is what
//! makes them meaningful:
//!
//! ```text
//! worlds/<world_id>/cards/character-<card_id>/
//!     card.json
//!     manifest.json
//! ```
//!
//! The manifest lists `files[]` (path, sha256, byte length) and carries a `content_hash` computed
//! *from that list*, so neither half can be changed without the other disagreeing. Reading a card
//! back therefore proves three things at once: every byte matches its digest, the file set is the
//! one the manifest names, and the manifest is the one that produced the content hash. Nothing
//! here reads a clock or a tick — the same card written twice is the same bytes twice.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::super::hash::Sha256;
use super::super::manifest::MANIFEST_FILE;
use super::super::paths::{self, Audit};
use super::super::write_artifact;
use super::{
    CARD_MANIFEST_SCHEMA_VERSION, REASON_CARD_CONTENT_HASH_MISMATCH,
    REASON_CARD_DESTINATION_NOT_WRITABLE, REASON_CARD_FILE_DIGEST_MISMATCH,
    REASON_CARD_FILE_SET_MISMATCH, REASON_CARD_MANIFEST_INVALID, REASON_CARD_NOT_FOUND,
    REASON_CARD_SCHEMA_VERSION_UNSUPPORTED, audit_error, is_card_id, is_lower_hex, reason_error,
};
use crate::ApiError;

/// Prefix inside the content hash, so a card hash can never be mistaken for a world export hash.
const CARD_CONTENT_HASH_PREFIX: &str = "wccard/1";

/// One payload file of a card artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CardFile {
    /// Path relative to the card directory (`card.json` / `world-card.json`).
    pub path: String,
    /// Lowercase hex SHA-256 of the file's bytes.
    pub sha256: String,
    /// File length in bytes.
    pub bytes: u64,
}

/// The `manifest.json` of a card artifact.
///
/// Exactly seven fields, and none of them is a timestamp: two exports of the same card must be the
/// same bytes, which a wall clock or a world tick would both break. `generator_version` is the
/// *world generator* version that produced the world the card came from, preserved verbatim on
/// import, so it is a fact about the world rather than about when the export happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CardManifest {
    /// Manifest schema version written (`1` today).
    pub schema_version: u32,
    /// `character-card` or `world-card`.
    pub export_kind: String,
    /// Canonical decimal `u32` generator version of the world.
    pub generator_version: String,
    /// The world the card lives in, 32 lowercase hex digits.
    pub world_id: String,
    /// The card's content-derived identity.
    pub card_id: String,
    /// Digest binding `export_kind`, `world_id`, `card_id` and `files[]`.
    pub content_hash: String,
    /// The payload files, sorted by path when hashed.
    pub files: Vec<CardFile>,
}

impl CardManifest {
    /// Builds a manifest for `payload` and computes its content hash.
    pub(crate) fn new(
        export_kind: &str,
        generator_version: &str,
        world_id: &str,
        card_id: &str,
        payload_path: &str,
        payload: &[u8],
    ) -> Self {
        let files = vec![CardFile {
            path: payload_path.to_owned(),
            sha256: super::super::sha256_hex(payload),
            bytes: payload.len() as u64,
        }];
        let content_hash = content_hash(export_kind, world_id, card_id, files.as_slice());
        Self {
            schema_version: CARD_MANIFEST_SCHEMA_VERSION,
            export_kind: export_kind.to_owned(),
            generator_version: generator_version.to_owned(),
            world_id: world_id.to_owned(),
            card_id: card_id.to_owned(),
            content_hash,
            files,
        }
    }

    /// The digest a manifest with these fields must carry.
    ///
    /// The framing is deliberately the same shape as the world export (`wcexport/1`): a header of
    /// fixed fields, then one line per file sorted by path. Including `card_id` is what stops a
    /// verified manifest from being re-pointed at a different card while keeping a valid digest.
    fn expected_content_hash(&self) -> String {
        content_hash(
            self.export_kind.as_str(),
            self.world_id.as_str(),
            self.card_id.as_str(),
            self.files.as_slice(),
        )
    }

    /// The exact bytes written to `manifest.json`.
    pub(crate) fn to_bytes(&self, correlation_id: &str) -> Result<Vec<u8>, ApiError> {
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|error| {
            ApiError::internal(
                format!("cannot serialise card manifest.json: {error}"),
                correlation_id,
            )
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// Parses and validates a `manifest.json` read from disk.
    pub(crate) fn parse(bytes: &[u8], correlation_id: &str) -> Result<Self, ApiError> {
        let manifest: Self = serde_json::from_slice(bytes).map_err(|error| {
            reason_error(
                REASON_CARD_MANIFEST_INVALID,
                format!("manifest.json is not a card manifest: {error}"),
                correlation_id,
            )
        })?;
        manifest.validate(correlation_id)?;
        Ok(manifest)
    }

    /// Every rule a card manifest must satisfy on its own.
    pub(crate) fn validate(&self, correlation_id: &str) -> Result<(), ApiError> {
        if self.schema_version != CARD_MANIFEST_SCHEMA_VERSION {
            return Err(reason_error(
                REASON_CARD_SCHEMA_VERSION_UNSUPPORTED,
                format!(
                    "manifest.json declares schema_version {}; this build supports up to {CARD_MANIFEST_SCHEMA_VERSION}",
                    self.schema_version
                ),
                correlation_id,
            ));
        }
        if self.export_kind != super::CHARACTER_CARD_KIND
            && self.export_kind != super::WORLD_CARD_KIND
        {
            return Err(reason_error(
                REASON_CARD_MANIFEST_INVALID,
                format!(
                    "export_kind {:?} is not one of [{:?}, {:?}]",
                    self.export_kind,
                    super::CHARACTER_CARD_KIND,
                    super::WORLD_CARD_KIND
                ),
                correlation_id,
            ));
        }
        if !super::is_canonical_u32(&self.generator_version) {
            return Err(reason_error(
                REASON_CARD_MANIFEST_INVALID,
                format!(
                    "generator_version {:?} is not a canonical decimal u32",
                    self.generator_version
                ),
                correlation_id,
            ));
        }
        if !is_lower_hex(&self.world_id, 32) {
            return Err(reason_error(
                REASON_CARD_MANIFEST_INVALID,
                format!(
                    "world_id {:?} is not 32 lowercase hex digits",
                    self.world_id
                ),
                correlation_id,
            ));
        }
        if !is_card_id(&self.card_id) {
            return Err(reason_error(
                REASON_CARD_MANIFEST_INVALID,
                format!("card_id {:?} is not a card identifier", self.card_id),
                correlation_id,
            ));
        }
        if !is_lower_hex(&self.content_hash, 64) {
            return Err(reason_error(
                REASON_CARD_MANIFEST_INVALID,
                "content_hash is not 64 lowercase hex digits",
                correlation_id,
            ));
        }

        if self.files.is_empty() {
            return Err(reason_error(
                REASON_CARD_MANIFEST_INVALID,
                "files[] is empty, so the manifest binds no content",
                correlation_id,
            ));
        }
        let paths: Vec<&str> = self.files.iter().map(|file| file.path.as_str()).collect();
        if let Err(rejection) = paths::check_case_collisions(paths.iter().copied()) {
            return Err(reason_error(
                rejection.reason.as_str(),
                rejection.message,
                correlation_id,
            ));
        }
        let mut seen: Vec<&str> = Vec::with_capacity(paths.len());
        let mut total = 0_u64;
        for file in &self.files {
            if seen.contains(&file.path.as_str()) {
                return Err(reason_error(
                    REASON_CARD_MANIFEST_INVALID,
                    format!("files[] lists {:?} more than once", file.path),
                    correlation_id,
                ));
            }
            seen.push(file.path.as_str());
            if let Err(rejection) = paths::validate_relative(&file.path) {
                return Err(reason_error(
                    rejection.reason.as_str(),
                    rejection.message,
                    correlation_id,
                ));
            }
            if let Err(rejection) = paths::check_file_size(&file.path, file.bytes) {
                return Err(reason_error(
                    rejection.reason.as_str(),
                    rejection.message,
                    correlation_id,
                ));
            }
            total = total.saturating_add(file.bytes);
            if !is_lower_hex(&file.sha256, 64) {
                return Err(reason_error(
                    REASON_CARD_MANIFEST_INVALID,
                    format!(
                        "files[{:?}].sha256 is not 64 lowercase hex digits",
                        file.path
                    ),
                    correlation_id,
                ));
            }
        }
        if let Err(rejection) = paths::check_total_size(total) {
            return Err(reason_error(
                rejection.reason.as_str(),
                rejection.message,
                correlation_id,
            ));
        }

        let expected = self.expected_content_hash();
        if expected != self.content_hash {
            return Err(reason_error(
                REASON_CARD_CONTENT_HASH_MISMATCH,
                format!(
                    "manifest.json content_hash {} does not bind its files[] (expected {expected})",
                    self.content_hash
                ),
                correlation_id,
            ));
        }
        Ok(())
    }
}

/// A card artifact that has been read back and verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CardArtifact {
    /// The verified manifest.
    pub(crate) manifest: CardManifest,
    /// The payload document's bytes, exactly as they are on disk.
    pub(crate) payload: Vec<u8>,
}

impl CardArtifact {
    /// Path of the payload document, relative to the card directory.
    pub(crate) fn payload_path(&self) -> &str {
        match self.manifest.files.first() {
            Some(file) => file.path.as_str(),
            None => super::CARD_FILE,
        }
    }
}

/// The payload file name a given export kind must use.
pub(crate) fn payload_name(export_kind: &str) -> &'static str {
    if export_kind == super::WORLD_CARD_KIND {
        super::WORLD_CARD_FILE
    } else {
        super::CARD_FILE
    }
}

/// Computes a card content hash.
///
/// `files` is sorted here rather than trusted to be sorted by the caller, so a manifest whose
/// `files[]` was reordered still hashes to the same value (and its digest cannot depend on JSON
/// array order).
fn content_hash(export_kind: &str, world_id: &str, card_id: &str, files: &[CardFile]) -> String {
    let mut sorted: Vec<&CardFile> = files.iter().collect();
    sorted.sort_by(|left, right| left.path.cmp(&right.path));

    let mut hasher = Sha256::new();
    hasher.update(CARD_CONTENT_HASH_PREFIX.as_bytes());
    hasher.update(b"\n");
    hasher.update(export_kind.as_bytes());
    hasher.update(b"\n");
    hasher.update(world_id.as_bytes());
    hasher.update(b"\n");
    hasher.update(card_id.as_bytes());
    hasher.update(b"\n");
    for file in sorted {
        hasher.update(file.path.as_bytes());
        hasher.update(b"\t");
        hasher.update(file.sha256.as_bytes());
        hasher.update(b"\t");
        hasher.update(file.bytes.to_string().as_bytes());
        hasher.update(b"\n");
    }
    super::super::hash::to_hex(&hasher.finish())
}

/// Reads a card directory and proves manifest and payload agree.
///
/// `expected_kind` is what the caller intends to read; a directory holding the other kind is a
/// `card-manifest-invalid` rather than a successful read of an unexpected artifact.
pub(crate) fn read_verified(
    directory: &Path,
    expected_kind: &str,
    correlation_id: &str,
) -> Result<CardArtifact, ApiError> {
    if let Err(audit) = paths::ensure_artifact_directory(directory) {
        if !directory.exists()
            && let Audit::Rejected(ref rejection) = audit
            && rejection.reason == paths::RejectReason::NotADirectory
        {
            return Err(reason_error(
                REASON_CARD_NOT_FOUND,
                format!("no card at {}", directory.display()),
                correlation_id,
            ));
        }
        return Err(audit_error(audit, correlation_id));
    }

    let manifest_path = match paths::audit_relative_file(directory, MANIFEST_FILE) {
        Ok(path) => path,
        Err(Audit::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
            return Err(reason_error(
                REASON_CARD_NOT_FOUND,
                format!(
                    "card directory {} has no {MANIFEST_FILE}",
                    directory.display()
                ),
                correlation_id,
            ));
        }
        Err(audit) => return Err(audit_error(audit, correlation_id)),
    };
    let manifest_bytes = fs::read(&manifest_path).map_err(|error| {
        ApiError::internal(
            format!("cannot read {}: {error}", manifest_path.display()),
            correlation_id,
        )
    })?;
    let manifest = CardManifest::parse(&manifest_bytes, correlation_id)?;
    if manifest.export_kind != expected_kind {
        return Err(reason_error(
            REASON_CARD_MANIFEST_INVALID,
            format!(
                "manifest.json export_kind {:?} is not {:?}",
                manifest.export_kind, expected_kind
            ),
            correlation_id,
        ));
    }

    let wanted = payload_name(expected_kind);
    if manifest.files.len() != 1 || manifest.files[0].path != wanted {
        return Err(reason_error(
            REASON_CARD_FILE_SET_MISMATCH,
            format!(
                "manifest.json must bind exactly [{wanted:?}], not {:?}",
                manifest
                    .files
                    .iter()
                    .map(|file| file.path.as_str())
                    .collect::<Vec<_>>()
            ),
            correlation_id,
        ));
    }

    let record = &manifest.files[0];
    let payload_path = match paths::audit_relative_file(directory, record.path.as_str()) {
        Ok(path) => path,
        Err(Audit::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
            return Err(reason_error(
                REASON_CARD_FILE_SET_MISMATCH,
                format!(
                    "manifest.json names {:?} but the card directory does not contain it",
                    record.path
                ),
                correlation_id,
            ));
        }
        Err(audit) => return Err(audit_error(audit, correlation_id)),
    };
    let payload = fs::read(&payload_path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            reason_error(
                REASON_CARD_FILE_SET_MISMATCH,
                format!("cannot read {:?}: {error}", record.path),
                correlation_id,
            )
        } else {
            ApiError::internal(
                format!("cannot read {}: {error}", payload_path.display()),
                correlation_id,
            )
        }
    })?;
    if payload.len() as u64 != record.bytes {
        return Err(reason_error(
            REASON_CARD_FILE_DIGEST_MISMATCH,
            format!(
                "{:?} is {} bytes but manifest.json says {}",
                record.path,
                payload.len(),
                record.bytes
            ),
            correlation_id,
        ));
    }
    let digest = super::super::sha256_hex(&payload);
    if digest != record.sha256 {
        return Err(reason_error(
            REASON_CARD_FILE_DIGEST_MISMATCH,
            format!(
                "{:?} hashes to {digest} but manifest.json says {}",
                record.path, record.sha256
            ),
            correlation_id,
        ));
    }
    reject_unknown_files(directory, correlation_id)?;

    Ok(CardArtifact { manifest, payload })
}

/// Refuses a card directory that holds anything besides its manifest and payload.
///
/// The file set is part of the artifact's meaning: a directory with extra files is not the
/// artifact the manifest describes, even if every listed file still matches.
fn reject_unknown_files(directory: &Path, correlation_id: &str) -> Result<(), ApiError> {
    let entries = fs::read_dir(directory).map_err(|error| {
        ApiError::internal(
            format!("cannot list {}: {error}", directory.display()),
            correlation_id,
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            ApiError::internal(
                format!("cannot list {}: {error}", directory.display()),
                correlation_id,
            )
        })?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == MANIFEST_FILE || name == super::CARD_FILE || name == super::WORLD_CARD_FILE {
            continue;
        }
        return Err(reason_error(
            REASON_CARD_FILE_SET_MISMATCH,
            format!(
                "card directory {} holds {name:?}, which is not part of a card artifact",
                directory.display()
            ),
            correlation_id,
        ));
    }
    Ok(())
}

/// Publishes a card artifact at `destination`, idempotently.
///
/// Returns `Ok(true)` when this call created the directory and `Ok(false)` when an identical
/// artifact was already there. A directory holding *different* content is refused instead of
/// overwritten: card ids are content addresses, so a different card under the same directory name
/// means the caller is confused about which card it is writing, and silently replacing it would
/// destroy the earlier one.
pub(crate) fn publish(
    destination: &Path,
    payload_path: &str,
    payload: &[u8],
    manifest: &CardManifest,
    correlation_id: &str,
) -> Result<bool, ApiError> {
    let manifest_bytes = manifest.to_bytes(correlation_id)?;
    match fs::symlink_metadata(destination) {
        Ok(metadata) => {
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                return Err(reason_error(
                    REASON_CARD_DESTINATION_NOT_WRITABLE,
                    format!(
                        "card destination {} is not a plain directory",
                        destination.display()
                    ),
                    correlation_id,
                ));
            }
            if identical_artifact(destination, payload_path, payload, &manifest_bytes) {
                return Ok(false);
            }
            Err(reason_error(
                REASON_CARD_DESTINATION_NOT_WRITABLE,
                format!(
                    "card destination {} already holds a different card",
                    destination.display()
                ),
                correlation_id,
            ))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            write_artifact(
                destination,
                &[(payload_path, payload)],
                &manifest_bytes,
                correlation_id,
            )
            .map_err(|error| {
                ApiError::new(
                    error.code,
                    format!(
                        "cannot write card artifact {}: {}",
                        destination.display(),
                        error.message
                    ),
                    correlation_id,
                )
            })?;
            // Read back what was actually written, so a successful create is never merely assumed.
            read_verified(destination, manifest.export_kind.as_str(), correlation_id)?;
            Ok(true)
        }
        Err(error) => Err(ApiError::internal(
            format!(
                "cannot inspect card destination {}: {error}",
                destination.display()
            ),
            correlation_id,
        )),
    }
}

/// Whether the directory already holds exactly these two files.
fn identical_artifact(
    directory: &Path,
    payload_path: &str,
    payload: &[u8],
    manifest_bytes: &[u8],
) -> bool {
    if fs::read(directory.join(MANIFEST_FILE)).ok().as_deref() != Some(manifest_bytes) {
        return false;
    }
    if fs::read(directory.join(payload_path)).ok().as_deref() != Some(payload) {
        return false;
    }
    let expected = [MANIFEST_FILE, payload_path];
    match fs::read_dir(directory) {
        Ok(entries) => {
            let mut names: Vec<String> = Vec::new();
            for entry in entries.flatten() {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
            names.len() == expected.len()
                && expected
                    .iter()
                    .all(|name| names.iter().any(|found| found == name))
        }
        Err(_) => false,
    }
}
