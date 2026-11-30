//! 世界导出与导入：`.wcexport/` 目录格式（JOB-0013 切片 A）。
//!
//! # 产物布局
//!
//! ```text
//! <name>.wcexport/
//!   manifest.json   the only entry point: describes every other file (§4.1)
//!   world.wcsnap    authoritative snapshot container (world-store format, 55-byte header)
//!   world.json      canonical WorldState JSON, for humans and diffs — NOT authoritative
//! ```
//!
//! `manifest.json` 最后写入，携带 `files[]`，记录每个负载文件的 SHA-256 与
//! 精确字节长度、快照头部摘要（`snapshot.payload_hash`），以及绑定整个文件集的
//! `content_hash`（见 [`content_hash_of`]）。导出会拒绝写入一个 `files[]` 无法
//! 如实描述其自身的产物：每个摘要都来自实际暂存的字节，且在暂存目录就位后
//! 会重新读取 manifest 并重新哈希每个文件，之后才报告导出成功。
//!
//! # 原子性
//!
//! `.wcexport` 目录先构建在同级暂存目录（`.<name>.tmp-<pid>-<seq>`）中，再用一次
//! `rename` 移动到目标位置。任意环节失败都会删除暂存目录并保持目标位置——它必须
//! 尚不存在——不被触碰，因此半写入的产物绝不会以导出名可见。导出故意拒绝已存在的
//! 目标而不覆盖它：调用方可以自行删除后重试，但本代码无法判断该已存在目录是先前的
//! 一次导出还是用户想保留的内容。
//!
//! # 导入时的权威来源
//!
//! 由 `world.wcsnap` 决定世界状态。`world.json` 只与它对照：当 JSON 缺失、无法解析，
//! 或描述的是另一个状态时，快照仍然胜出，且报告会显示 `json_mismatch = true`（§4.1）。
//! 过时的文本视图是一种事实，而非错误。
//!
//! # 确定性
//!
//! 此处不读取任何墙钟。`exported_at_tick` 是世界自身的 tick，`files[]` 按路径排序，
//! 且 manifest 是带末尾换行的美化 JSON，因此对同一个世界导出两次会产生完全相同的字节。
//!
//! # 导入安全性
//!
//! 导入从不扫描产物目录：它解析 `manifest.json`，然后按列出顺序精确打开 `files[]`
//! 指定的路径。[`paths`] 会校验每个路径，拒绝链接与大小写冲突，并在读取任何文件之前
//! 强制执行 512 MiB / 2 GiB 预算；随后每个文件流经 SHA-256 且必须与 manifest 匹配。
//! 导入的世界通过常规 save sink 安装，再从磁盘重新打开，只报告真正能重新加载的状态。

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

/// 计算 manifest 文件集的规范 `content_hash`。
///
/// 契约将 `content_hash` 冻结为 64 位十六进制字段，但把其输入留给实现决定，因此它在
/// 此定义并对外暴露：该摘要是以下内容的 SHA-256：
///
/// ```text
/// wcexport/1
/// <export_kind>
/// <world_id>
/// <path>\t<sha256>\t<bytes>
/// …                     (one line per file, sorted by path)
/// ```
///
/// 排序使摘要与 `files[]` 顺序无关；制表符和换行符不可能出现在 [`paths::validate_relative`]
/// 所接受的路径中，因此编码是无歧义的。暴露该函数可让发布校验工具和任何外部审计者
/// 自行重算该值，而无需信任本 crate。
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

/// 将一个世界导出为 `<destination>` 处的 `.wcexport` 目录。
///
/// 事实来源是该世界最新一次*已提交*的存档，通过其存档索引读取，因此导出绝不会与
/// 内存中的会话竞态：它要么看到上一个已提交的世代，要么看到当前世代，绝不会看到
/// 应用了一半的 tick。
///
/// # 错误
///
/// * [`ErrorCode::InvalidArgument`]：当 `world_id_hex` 不是世界 id、该世界没有已提交的
///   存档，或 `destination` 已存在 / 没有可用的父目录时。
/// * [`ErrorCode::SnapshotCorrupt`] / [`ErrorCode::SnapshotVersionUnsupported`]：当已提交的
///   快照无法被本构建解码时。
/// * [`ErrorCode::Internal`]：用于 IO 失败，以及存档索引与其指向的快照头部不一致这种
///   （本应不可能发生）的情况。
pub fn export_world(
    data_dir: &Path,
    destination: &Path,
    world_id_hex: &str,
    app_version: &str,
    correlation_id: &str,
) -> Result<ExportReport, ApiError> {
    // 计数接缝：一次尝试。失败的导出仍必须出现在包中，因为「用户按了导出但被拒绝」
    // 正是支持人员需要看到的事实。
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

/// [`export_world`] 的主体，不含计数接缝。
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

/// 读取世界最新一次已提交的存档，并解析其字节所在位置。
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

/// 解码快照容器，在解码负载之前就拒绝不受支持的 schema。
///
/// 先检查头部，这样由更新构建写入的产物会报告
/// [`ErrorCode::SnapshotVersionUnsupported`]，而不是笼统的损坏错误。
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

/// 解码一个已通过头部检查的快照的世界负载。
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

/// 将一个世界状态美化打印为 `world.json` 字节（末尾带换行）。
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

/// 将文件系统审计结果映射到契约的错误形态。
///
/// 已冻结的路径安全原因通过 `details.reason` 传递；普通的 IO 失败（列出的文件缺失、
/// 访问被拒）仍然是 `INVALID_ARGUMENT`，但不携带原因，因为凭空编造一个原因会悄悄
/// 扩大这个封闭的原因集合。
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

/// 将 manifest 校验失败映射到契约的错误形态。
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

/// 一个序列号，用于在单个进程内保持暂存目录名称唯一。
fn next_staging_sequence() -> u64 {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    SEQUENCE.fetch_add(1, Ordering::Relaxed)
}

/// 将每个负载文件连同 manifest 暂存在同级目录中，然后重命名到目标位置。
///
/// manifest 最后写入，在其描述的每个文件都已存在之后，因此暂存目录绝不会被误认作
/// 完整产物。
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

/// 写入一个暂存文件；若路径有父目录则一并创建。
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

/// 重新读取一个已完成的产物，并证明其 `manifest.json` 精确描述了它。
///
/// 正是这项检查让「没有半写入的产物」可被观察到：只有当磁盘上的产物作为产物通过校验、
/// 且每个文件的摘要与长度都与随附的 manifest 匹配时，导出才会报告成功。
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

        // 每个被绑定的字段都影响结果。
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
