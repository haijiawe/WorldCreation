//! API 的模型一侧：用户触发的下载，以及面板轮询的东西。
//!
//! 每个进程一次传输，归 `app-api` 所有，因为 `studio-host` 只能依赖这个 crate
//! （`docs/dependency-rules.json`），而 `model-client` 这条依赖边落在这里。

pub mod download;

pub use download::{DownloadSlot, DownloadState, DownloadStatus, start};
pub use model_client::integrity::ExpectedModelFile;

/// 构建下载用来校验的期望值。
///
/// 以函数的形式再导出，而不是通过这个 crate 的公开界面直接暴露 model_client 的类型：
/// 宿主只能依赖 app-api，所以它需要的每个 model-client 类型都必须能
/// 从这里够得着。
#[must_use]
pub fn expected_file(size_bytes: u64, sha256: impl Into<String>) -> ExpectedModelFile {
    ExpectedModelFile::of_size_and_sha256(size_bytes, sha256)
}
