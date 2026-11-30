//! 把一个 `.wcexport/` 目录导入本地数据目录（JOB-0013 §4.2）。
//!
//! 操作顺序*本身*就是安全属性：
//!
//! 1. the artifact root must be a real directory (not a link);
//! 2. `manifest.json` 与任何 payload 文件一样经由同一套路径审计读取，严格
//!    解析，并做完整校验 —— schema、kind、世界 id、快照描述、每一个
//!    `files[]` 路径、大小写不敏感的重名冲突、单文件与总大小的预算，以及
//!    `content_hash` 绑定；
//! 3. 只有到那时才按列出的顺序打开每个列出路径，让内容流经 SHA-256
//!    与声明的摘要和字节数比对。`files[]` 之外的任何东西都从不打开，
//!    目录也从不被扫描；
//! 4. 快照容器被解码，其头部在 payload 被信任之前与
//!    `manifest.snapshot` 交叉核对；
//! 5. `world.json` 只被*比对*，从不被信任：快照胜出，不一致会
//!    被报告为 `json_mismatch = true`；
//! 6. 世界通过常规的 save sink 安装到一个全新的世界目录，
//!    再从磁盘重新打开，报告所描述的是实际重新加载出来的状态。
//!
//! 步骤 3–6 针对一个世界目录运行，任何失败都会再次删除该目录，因此
//! 失败的导入绝不会留下半安装的世界。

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

/// 导入 `source` 处的产物，并将其作为世界安装到 `data_dir` 下。
///
/// # Errors
///
/// * 产物或请求有任何问题时用 [`ErrorCode::InvalidArgument`]：不是
///   目录、`manifest.json` 不可读、manifest schema 不受支持、某个 payload
///   文件未通过摘要或长度校验、快照与 manifest 不一致、
///   快照所持的世界与 manifest 所指不同、路径安全违规
///   （附 `details.reason`），或世界 id 已安装。
/// * [`ErrorCode::SnapshotVersionUnsupported`]：当快照 schema 比本
///   构建所理解的更新时。
/// * 当容器或其 payload 无法解码时用 [`ErrorCode::SnapshotCorrupt`]。
/// * 写入数据目录期间的 IO 失败用 [`ErrorCode::Internal`]。
pub fn import_world(
    data_dir: &Path,
    source: &Path,
    correlation_id: &str,
) -> Result<ImportReport, ApiError> {
    // 计数接缝：记录一次尝试，理由与 `export_world` 统计尝试次数相同。
    let outcome = import_world_inner(data_dir, source, correlation_id);
    crate::diagnostics::record_op(crate::diagnostics::DiagnosticsOp::WorldImport);
    if let Err(error) = &outcome {
        crate::diagnostics::record_error(error, "import_world");
    }
    outcome
}

/// [`import_world`] 的主体，不含计数接缝。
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

    // 只会打开列出的路径，且每个都在其字节被使用前校验。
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

    // 快照胜出；过期或被改动的世界.json 会被报告，绝不静默修复。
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

    // 从这里开始，任何失败都会再次移除世界目录。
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
        // `0` 向 sink 请求一个新世界的下一个 generation（这是它的第一次保存）。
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

/// 除非导入已完成，否则再次移除世界目录。
///
/// 守卫在目录一被创建时就武装起来，因此它下面的每个提前返回 ——
/// 包括无 panic 的错误路径 —— 都会清理，而不是留下一个索引
/// 无法加载的世界。
pub(crate) struct WorldInstall {
    root: std::path::PathBuf,
    armed: bool,
}

impl WorldInstall {
    /// 守卫生效：目录一旦建出来，之后的任何失败都会把它删掉。
    pub(crate) fn arm(root: std::path::PathBuf) -> Self {
        Self { root, armed: true }
    }

    /// 保留该目录（导入成功）。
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
