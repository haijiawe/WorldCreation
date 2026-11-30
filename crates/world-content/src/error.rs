//! 载入内容包时可能出什么错。

use thiserror::Error;

/// 一个无法直接使用的内容包。
///
/// 每个变体都点明它来自哪份文档：内容包是手工撰写的，而这条消息就是内容作者能拿到的
/// 全部诊断信息 —— 一条不带文件路径的裸 `serde` 错误无法指导修复。
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ContentError {
    /// 内容包目录读不了。
    #[error("content: cannot read {path}: {reason}")]
    Io {
        /// 失败的路径，相对于内容包根目录。
        path: String,
        /// 操作系统给出的消息。
        reason: String,
    },

    /// 某份文档不是其声明形状的合法 JSON。
    #[error("content: {path} is invalid: {reason}")]
    Parse {
        /// 失败的路径，相对于内容包根目录。
        path: String,
        /// 解析器消息，含行号与列号。
        reason: String,
    },

    /// 某份文档的 `dataset_version` 与清单不一致。
    #[error("content: {path} declares dataset_version {found}, manifest says {expected}")]
    DatasetVersionMismatch {
        /// 出错文档的路径。
        path: String,
        /// 清单声明的版本。
        expected: u32,
        /// 文档声明的版本。
        found: u32,
    },

    /// 清单里列出的某个文件在磁盘上不存在。
    #[error("content: {path} is listed in the manifest but missing from disk")]
    MissingFile {
        /// 清单里列出的路径。
        path: String,
    },

    /// 内容包声明的 dataset 版本为 0，任何世界都不得引用它。
    #[error("content: dataset_version 0 is not a valid pack version")]
    ZeroDatasetVersion,

    /// 内容包必须携带的某份文档不在清单里。
    #[error("content: the manifest does not list {path}")]
    UnlistedDocument {
        /// 载入方需要的文档。
        path: String,
    },

    /// 某份文档能解析，但它的各张表对不齐。
    ///
    /// 这是最值得注意的一类失败：JSON 格式良好、每个字段都认识，但某张矩阵的列数与
    /// 它为之下标索引的代码表对不上。照读会悄悄用错列，所以宁可拒绝整个内容包。
    #[error("content: {path} is structurally inconsistent: {reason}")]
    Structure {
        /// 出错文档的路径。
        path: String,
        /// 哪里对不齐。
        reason: String,
    },
}
impl ContentError {
    /// 这个错误所涉及的内容包内文档。
    ///
    /// 涉及整个内容包的变体报告清单文件，因为那才是作者必须去改的文件。
    #[must_use]
    pub fn path(&self) -> &str {
        match self {
            Self::Io { path, .. }
            | Self::Parse { path, .. }
            | Self::DatasetVersionMismatch { path, .. }
            | Self::MissingFile { path }
            | Self::UnlistedDocument { path }
            | Self::Structure { path, .. } => path,
            Self::ZeroDatasetVersion => "manifest.json",
        }
    }
}
