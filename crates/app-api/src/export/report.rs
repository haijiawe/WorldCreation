//! `export_world` 与 `import_world` 跨 IPC 的报告（JOB-0013 §4.1/§4.2）。
//!
//! 这些是唯一以世界形状离开 `app-api` 交给 studio 宿主的取值：
//! 命令层把它们交给前端，并记录 correlation id。两者都是扁平结构、
//! JSON 安全的（线上不出现 `u64`），并且会被生成进 `packages/contracts`，靠的是
//! `just generate`，所以字段改动不会悄悄与 TypeScript 侧脱节。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `export_world` 产出了什么。
///
/// 产物本身是一个目录；`directory` 是它落地的位置，`content_hash` 是
/// 清单的绑定摘要，因此调用方可以记下一些之后无需
/// 打开产物就能校验的东西。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ExportReport {
    /// 写入的清单 schema 版本（今天为 `1`）。
    pub schema_version: u32,
    /// 写入的导出种类（本切片为 `"world"`）。
    pub export_kind: String,
    /// 世界标识符，32 位十六进制数字。
    pub world_id: String,
    /// 产物导出时的世界 tick，以十进制字符串表示；绝不是墙钟。
    pub exported_at_tick: Option<String>,
    /// 写出的 `.wcexport` 目录的绝对路径。
    pub directory: String,
    /// `manifest.json`'s `content_hash`.
    pub content_hash: String,
    /// 导出世界的 `blake3` 状态哈希，64 位十六进制数字。
    pub state_hash: String,
    /// 写出的 payload 文件数（`files[]` 的长度）。
    pub file_count: u32,
    /// 写出的 payload 总字节数，十进制字符串。
    pub bytes_written: String,
    /// 产生这份报告的命令的 correlation id。
    pub correlation_id: String,
}

/// `import_world` 装进去的东西。
///
/// `json_mismatch` 会被报告出来，绝不隐藏：快照才是权威，所以一份过期或被
/// 手工改过的 `world.json` 是调用方必须能看到的事实（§4.1）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ImportReport {
    /// 读到的清单 schema 版本（今天为 `1`）。
    pub schema_version: u32,
    /// 从清单里读到的导出种类。
    pub export_kind: String,
    /// 世界标识符，32 位十六进制数字。
    pub world_id: String,
    /// 导入的世界的 tick，十进制字符串。
    pub tick: String,
    /// 导入的世界的修订号，十进制字符串。
    pub revision: String,
    /// 导入 payload 的快照 schema 版本。
    pub snapshot_schema_version: u32,
    /// 世界装好并从磁盘重新加载之后的 `blake3` 状态哈希。
    pub state_hash: String,
    /// `world.json` 缺失、无法解析或与快照不一致时为 true。
    pub json_mismatch: bool,
    /// 校验过的 payload 文件数（`files[]` 的长度）。
    pub file_count: u32,
    /// 校验过的 payload 总字节数，十进制字符串。
    pub bytes_imported: String,
    /// 产生这份报告的命令的 correlation id。
    pub correlation_id: String,
}
