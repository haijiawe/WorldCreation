//! `.wcexport/` 产物中的 `manifest.json`：形状、写入与严格解析。
//!
//! # 冻结形状（JOB-0013 §4.1）
//!
//! 下面的字段顺序*就是*磁盘上的顺序：`schema_version`、`export_kind`、
//! `exported_by`、`exported_at_tick`、`world_id`、`snapshot`、`content_dataset_version`、
//! `content_hash`、`files`。`manifest.json` 是产物唯一的入口，因此导入侧使用
//! `deny_unknown_fields` 反序列化它，并在打开任何一个载荷文件之前校验每个字段。
//! 一份不描述这一精确产物格式的清单会被拒绝，而不是被部分接受。
//!
//! # `content_hash`
//!
//! 契约把 `content_hash` 冻结为 64 位十六进制字段，但未定义其输入，因此本模块以确定性
//! 方式将其定义为以下规范文本的 SHA-256：
//!
//! ```text
//! wcexport/1
//! <export_kind>
//! <world_id>
//! <path>\t<sha256>\t<bytes>
//! …            （每个 files[] 条目一行，按路径排序）
//! ```
//!
//! 制表符与换行符无法出现在经 [`crate::export::paths`] 校验的路径中（控制字符会被
//! 拒绝），因此该编码是无歧义的。排序使摘要与 `files[]` 顺序无关，而每个参与绑定的字段
//! 本身都经过校验，所以两份具有相同 `content_hash` 的清单描述的是同一组载荷。
//!
//! # `exported_at_tick`
//!
//! 这是*世界* tick，以十进制字符串承载；当没有可描述的世界时为 `null`。它刻意不是墙钟
//! 时间戳：墙钟会让同一个世界在每次运行时导出得到不同的字节，而往返测试会将其视为缺陷。

use serde::{Deserialize, Serialize};

use super::hash::sha256_hex;
use super::paths::{self, Rejection};

/// 清单文件名，相对于产物根目录。
pub(crate) const MANIFEST_FILE: &str = "manifest.json";
/// 人类可读（非权威）世界 JSON 的文件名。
pub(crate) const WORLD_JSON: &str = "world.json";
/// 权威快照容器的文件名。
pub(crate) const WORLD_SNAPSHOT: &str = "world.wcsnap";
/// 本构建写入与读取的唯一清单 schema 版本。
pub(crate) const MANIFEST_SCHEMA_VERSION: u32 = 1;
/// 本构建写入与读取的唯一内容数据集版本。
pub(crate) const CONTENT_DATASET_VERSION: u32 = 1;
/// 完整世界产物的导出类型。
pub(crate) const EXPORT_KIND_WORLD: &str = "world";
/// §4.1 允许清单声明的每一种导出类型。
pub(crate) const EXPORT_KINDS: [&str; 4] = ["world", "character", "chart", "world_with_assets"];
/// [`Manifest::compute_content_hash`] 所哈希的规范文本前缀。
const CONTENT_HASH_PREFIX: &str = "wcexport/1";

/// 清单被拒绝的原因。
///
/// 路径安全与大小违规保留其冻结的 §4.2 原因，以便调用方将其放入 `details.reason`；
/// 其他所有违规都是一条普通消息。将两者区分开来，正是防止封闭的原因集合不断长出
/// 一个兜底条目的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ManifestError {
    /// 结构性违规或冻结字段违规。
    Invalid(String),
    /// 带冻结原因的 §4.2 路径安全或大小违规。
    Rejected(Rejection),
}

impl ManifestError {
    /// 人类可读的解释，无论是否带原因。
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

/// `snapshot` 块：描述权威容器文件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SnapshotBlock {
    /// 容器相对于产物的路径；目前恰好是 [`WORLD_SNAPSHOT`]。
    pub path: String,
    /// 记录在容器头部的载荷哈希，64 位小写十六进制数字。
    pub payload_hash: String,
    /// 记录在容器头部的载荷长度，单位为字节。
    pub payload_len: u64,
    /// 记录在容器头部的快照 schema 版本。
    pub schema_version: u32,
}

/// 一条 `files[]` 条目：一个载荷文件、其摘要及其长度。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileRecord {
    /// 使用 `/` 分隔符、相对于产物的路径。
    pub path: String,
    /// 文件字节的 SHA-256，64 位小写十六进制数字。
    pub sha256: String,
    /// 文件的确切字节长度。
    pub bytes: u64,
}

/// 完整的 `manifest.json` 文档，采用冻结的字段顺序。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    /// 清单 schema 版本；[`MANIFEST_SCHEMA_VERSION`]。
    pub schema_version: u32,
    /// [`EXPORT_KINDS`] 之一。
    pub export_kind: String,
    /// 生成产物的应用版本，自由格式但不可为空。
    pub exported_by: String,
    /// 导出时的世界 tick，以十进制字符串表示；无世界时为 `null`。
    pub exported_at_tick: Option<String>,
    /// 世界标识符，32 位小写十六进制数字。
    pub world_id: String,
    /// 权威容器描述。
    pub snapshot: SnapshotBlock,
    /// 内容数据集版本；[`CONTENT_DATASET_VERSION`]。
    pub content_dataset_version: u32,
    /// 将本清单与其载荷集绑定在一起的摘要（见模块文档）。
    pub content_hash: String,
    /// 除 `manifest.json` 之外的每个载荷文件，按路径排序。
    pub files: Vec<FileRecord>,
}

impl Manifest {
    /// 将清单序列化为带结尾换行的美化 JSON。
    ///
    /// # 错误
    ///
    /// 这些普通字段的序列化在实践中不会失败；错误被向外传递而非 unwrap，以免畸形值
    /// 使进程中止。
    pub(crate) fn to_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// 为 `export_kind`、`world_id`、`files` 重新计算规范内容哈希。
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

    /// 本清单的载荷集所隐含的内容哈希。
    pub(crate) fn expected_content_hash(&self) -> String {
        Self::compute_content_hash(&self.export_kind, &self.world_id, &self.files)
    }

    /// 解析并完整校验一份清单文档。
    ///
    /// # 错误
    ///
    /// 一个 [`ManifestError`]，指出第一条被违反的规则。
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, ManifestError> {
        let manifest: Self = serde_json::from_slice(bytes).map_err(|error| {
            ManifestError::Invalid(format!(
                "manifest.json is not a valid export manifest: {error}"
            ))
        })?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// 不接触文件系统，依据 §4.1 与 §4.2 校验一份已解析的清单。
    ///
    /// # 错误
    ///
    /// 第一条被违反的规则，形式为必填字段错误、冻结的路径安全原因，或大小预算违规。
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

/// 当 `text` 是能放入 `u64` 的非空 ASCII 数字串时为真。
fn is_decimal(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && text.parse::<u64>().is_ok()
}

/// 当 `text` 恰好是 `width` 位小写 ASCII 十六进制数字时为真。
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

    /// 在编辑 `files[]` 之后重新计算内容哈希，使测试能抵达其针对的规则，而不总是先被
    /// 内容哈希绑定绊住。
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

    /// 即使每个列出的摘要看起来都合理，陈旧的 `content_hash` 也必须被捕获：
    /// 正是这一绑定使 `files[]` 成为一项承诺，而不是一句注释。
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

        // 总预算：五个达到单文件上限的文件在整体上超过 2 GiB，而每个单独看都是合法的。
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
