//! 通往语言模型的唯一一道门。
//!
//! 业务代码永远看不到 HTTP。world-ai 决定*问什么*、以及一条回复意味着什么；本 crate 决定
//! *怎么问*，并把每种传输层失败收敛为一个稳定的 [`types::ModelError`] 变体。
//!
//! 组成如下：
//!
//! * [`port::ModelPort`] —— 所有调用方都针对它编写的异步 trait。
//! * [`llama::LlamaServerPort`] —— 面向本地 `llama-server` 进程的 OpenAI 兼容适配器。
//! * [`anthropic::AnthropicMessagesPort`] —— 面向托管端点的 Anthropic Messages 适配器
//!   （契约 §4.8），第二个 `ModelPort`。
//! * [`sidecar::SidecarHandle`] —— 该进程的启动/健康检查/停止，使 app-api 能持有它的生命
//!   周期，却不必知道任何一个 llama.cpp 参数。
//! * [`integrity`] —— 回答「这个路径上的文件是不是它自称的那个模型，以及是否还有空间写下
//!   下一个」，而且不把数 GB 的 `.gguf` 读进内存。
//! * [`fetch`] —— 文件如何抵达那个路径：可续传、可取消、带磁盘检查的下载，只安装通过自身
//!   校验的字节，外加它之前那道「是否需要更新」的判断。
//!
//! 确定性说明：这里没有任何东西位于 tick 路径上。一次 `ModelPort` 调用允许耗时数秒；正是
//! 调用方（`app-api`）永不在我们身上阻塞，世界才得以继续推进 tick。

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod anthropic;
pub mod error;
pub mod fetch;
pub mod integrity;
pub mod llama;
pub mod media;
pub mod mock;
pub mod port;
pub mod sidecar;
pub mod types;

pub use anthropic::AnthropicMessagesPort;
pub use fetch::{
    FetchError, FetchLimits, FetchOutcome, FetchProgress, FetchRequest, FixedSpaceProbe,
    ModelFetcher, PartialContentProblem, SpaceProbe, SystemSpaceProbe, UpdateDecision,
    UpdateVerdict, classify_report, decide_update, part_path, validate_source_url,
};
pub use integrity::{
    DiskSpaceReport, ExpectedModelFile, FileDigest, IntegrityError, ModelFileReport,
    ModelFileStatus, check_disk_space, hash_file_sha256, verify_model_file,
};
// CAP-096：图像与语音。和 `port` 并列的第二个端面——业务代码同样看不到 HTTP。
pub use media::{
    AudioFormat, ImageOptions, MAX_TIMEOUT_MS, MediaAsset, MediaConfig, MediaError, MediaHealth,
    MediaKind, MediaPort, MediaRequest, OpenAiMediaPort, REASON_NOT_CONFIGURED, SpeechOptions,
};
pub use port::{CancelToken, ModelPort};
pub use types::{
    ChatMessage, ChatRole, FinishReason, JsonSchemaSpec, Latency, ModelError, ModelHealth,
    ModelRequest, ModelResponse, Sampling, Usage,
};
