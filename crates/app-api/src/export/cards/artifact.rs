//! 磁盘上的卡工件：一份 payload 文档，外加一个绑定它的 `manifest.json`。
//!
//! 卡目录是一个 *封闭* 工件。它恰好容纳两个文件，而清单正是
//! 使它们有意义的东西：
//!
//! ```text
//! worlds/<world_id>/cards/character-<card_id>/
//!     card.json
//!     manifest.json
//! ```
//!
//! 清单列出 `files[]`（路径、sha256、字节长度），并携带一个
//! *由该列表* 计算出的 `content_hash`，因此任何一半被改动，另一半都会与之不符。读回一张卡
//! 因此同时证明三件事：每个字节都匹配其摘要、文件集合正是清单所指
//! 的那一套、清单正是产生该内容哈希的那一份。这里没有任何
//! 东西读取时钟或 tick——同一张卡写两次就是同样的字节两次。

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

/// 内容哈希中的前缀，使卡哈希绝不会被误认为世界导出哈希。
const CARD_CONTENT_HASH_PREFIX: &str = "wccard/1";

/// 卡工件的一份 payload 文件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CardFile {
    /// 相对于卡目录的路径（`card.json` / `world-card.json`）。
    pub path: String,
    /// 该文件字节的小写十六进制 SHA-256。
    pub sha256: String,
    /// 文件长度，单位为字节。
    pub bytes: u64,
}

/// 卡工件的 `manifest.json`。
///
/// 恰好七个字段，且没有一个是时间戳：同一张卡的两次导出必须是
/// 同样的字节，而挂钟或世界 tick 都会破坏这一点。`generator_version` 是
/// 产生该卡所属世界的 *世界生成器* 版本，在导入时逐字保留，
/// 因此它是关于世界的事实，而不是关于导出何时发生的事实。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CardManifest {
    /// 写入的清单 schema 版本（今天是 `1`）。
    pub schema_version: u32,
    /// `character-card` or `world-card`.
    pub export_kind: String,
    /// 世界的规范十进制 `u32` 生成器版本。
    pub generator_version: String,
    /// 卡所在的世界，32 位小写十六进制。
    pub world_id: String,
    /// 卡的内容派生身份。
    pub card_id: String,
    /// 绑定 `export_kind`、`world_id`、`card_id` 与 `files[]` 的摘要。
    pub content_hash: String,
    /// payload 文件，哈希时按路径排序。
    pub files: Vec<CardFile>,
}

impl CardManifest {
    /// 为 `payload` 构建清单并计算其内容哈希。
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

    /// 具有这些字段的清单必须携带的摘要。
    ///
    /// 定界刻意与世界导出（`wcexport/1`）同形：先是固定
    /// 字段的头部，然后每个文件按路径排序一行。包含 `card_id` 正是阻止一份
    /// 已校验的清单被重新指向另一张卡而仍保持有效摘要的原因。
    fn expected_content_hash(&self) -> String {
        content_hash(
            self.export_kind.as_str(),
            self.world_id.as_str(),
            self.card_id.as_str(),
            self.files.as_slice(),
        )
    }

    /// 写入 `manifest.json` 的确切字节。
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

    /// 解析并校验从磁盘读到的 `manifest.json`。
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

    /// 卡清单自身必须满足的每一条规则。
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

/// 一个已被读回并校验的卡工件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CardArtifact {
    /// 已校验的清单。
    pub(crate) manifest: CardManifest,
    /// payload 文档的字节，与它们磁盘上的样子完全一致。
    pub(crate) payload: Vec<u8>,
}

impl CardArtifact {
    /// payload 文档的路径，相对于卡目录。
    pub(crate) fn payload_path(&self) -> &str {
        match self.manifest.files.first() {
            Some(file) => file.path.as_str(),
            None => super::CARD_FILE,
        }
    }
}

/// 给定导出类型必须使用的 payload 文件名。
pub(crate) fn payload_name(export_kind: &str) -> &'static str {
    if export_kind == super::WORLD_CARD_KIND {
        super::WORLD_CARD_FILE
    } else {
        super::CARD_FILE
    }
}

/// 计算卡内容哈希。
///
/// `files` 在此被排序，而不是信任调用方已排序，因此一份
/// `files[]` 被重排过的清单仍散列出相同的值（其摘要也无法依赖 JSON
/// 数组顺序）。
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

/// 读取一个卡目录并证明清单与 payload 一致。
///
/// `expected_kind` 是调用方打算读取的类型；持有另一种类型的目录是
/// `card-manifest-invalid`，而不是对意外工件的成功读取。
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

/// 拒绝持有除清单与 payload 之外任何东西的卡目录。
///
/// 文件集合是工件含义的一部分：带有多余文件的目录不是
/// 清单所描述的工件，即使列出的每个文件仍然匹配。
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

/// 在 `destination` 以幂等方式发布一个卡工件。
///
/// 本次调用创建了该目录时返回 `Ok(true)`，当相同
/// 工件已经存在时返回 `Ok(false)`。持有 *不同* 内容的目录会被拒绝，而不是
/// 被覆盖：卡 id 是内容地址，因此同一目录名下出现不同的卡
/// 意味着调用方搞不清楚自己在写哪张卡，静默替换会
/// 毁掉更早的那一张。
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
            // 读回实际写入的内容，因此一次成功的创建绝不只是被假定。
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

/// 该目录是否已经恰好持有这两个文件。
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
