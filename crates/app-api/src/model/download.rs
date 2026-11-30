//! 模型下载：每个进程一次传输，由 API 层而非宿主层拥有
//! （即 CAP-111 缺失的调用方）。
//!
//! # 为什么它位于 `app-api` 而不是桌面宿主
//!
//! `docs/dependency-rules.json` 规定 `studio-host -> ["app-api"]`。宿主不得依赖
//! `model-client`，但 `app-api` 已经依赖了它——它正是拥有 `ModelPort` 边界的 crate。该特性的
//! 初版把这个适配器放进宿主，正因为这个原因而无法编译通过；
//! 把它移到这里不是偏好，而是边界。
//!
//! # 缺的是什么，什么并不缺
//!
//! `model-client::fetch` 自 JOB-0024 起就已完整：分块传输、从 `.part` 续传、
//! 写入前空间检查、大小 + sha256 校验、原子安装、十六种类型化的 `FetchError`
//! 错误码。`model-client::integrity` 校验磁盘上的文件。**两者在任何产品
//! 路径中都没有调用方。** 本模块就是那个调用方；它自身不添加任何传输逻辑。
//!
//! # 轮询，而非事件
//!
//! `status` 与 `cancel` 不接受参数，因为每个进程至多运行一次传输。轮询
//! 返回*状态*，因此丢失一次采样或页面重载都能自行修复，而错过一个事件会让
//! 进度条永远冻结。传输在自己的线程上运行，因此没有调用会阻塞。
//!
//! # 本模块与面板必须达成一致的两处形状
//!
//! * **字节计数以十进制字符串传递。** 4 GB 的模型超出 JavaScript 的精确整数
//!   范围，且本仓库已把 `bytes_written`、`tick` 与 `revision` 作为字符串发送。
//! * **`fraction_milli` 是千分数（0–1000），不是百分比。** `FetchProgress::fraction_milli`
//!   已经计算好了；在此换算会让宿主的 500 与面板的 50% 不一致。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use model_client::CancelToken;
use model_client::fetch::{FetchProgress, FetchRequest, ModelFetcher};
use model_client::integrity::ExpectedModelFile;

/// 下载的状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    /// 本进程内尚未启动任何下载。
    Idle,
    /// 一个工作线程正在传输。
    Running,
    /// 文件已安装并通过校验。
    Done,
    /// 传输已停止；原因见 `wire_code`。
    Failed,
    /// 调用方触发了取消令牌；`.part` 文件保留以便续传。
    Cancelled,
}

impl DownloadState {
    /// 面板据以分支的稳定线上标识词。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// 传输的一次快照。
///
/// 之所以实现 `Serialize`，是因为它是某个 Tauri 命令的返回值；字段名就是面板编写所依据的
/// 线上契约（`downloaded_bytes`、`fraction_milli`、……），因此重命名其中一个，
/// 对两端都是破坏性变更。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct DownloadStatus {
    /// 下载的状态。
    pub state: DownloadState,
    /// 磁盘上的字节数，包含任何续传的前缀。十进制字符串。
    pub downloaded_bytes: String,
    /// 已知时的预期总量。十进制字符串。
    pub total_bytes: Option<String>,
    /// 以千分数表示的进度（0–1000），总量未知时为 `None`。
    pub fraction_milli: Option<u32>,
    /// 校验通过的文件将占据的路径。
    pub target_path: Option<String>,
    /// 已安装文件校验通过后的小写十六进制 sha256。
    pub sha256: Option<String>,
    /// 来自 `.part` 文件而非网络的字节数。
    pub resumed_from_bytes: String,
    /// `state` 为 `Failed` 时，这里是 `FetchError::wire_code()`。
    pub wire_code: Option<String>,
    /// `state` 为 `Failed` 时，后端自己的原始消息。
    pub message: Option<String>,
    /// 产生此快照的那次调用的关联 id。
    pub correlation_id: String,
}

impl DownloadStatus {
    /// 尚未启动任何下载时的快照。
    #[must_use]
    pub fn idle(correlation_id: &str) -> Self {
        Self {
            state: DownloadState::Idle,
            downloaded_bytes: "0".to_owned(),
            total_bytes: None,
            fraction_milli: None,
            target_path: None,
            sha256: None,
            resumed_from_bytes: "0".to_owned(),
            wire_code: None,
            message: None,
            correlation_id: correlation_id.to_owned(),
        }
    }

    /// 传输被接受那一刻、首次进度上报之前的快照。
    ///
    /// 立即返回 `Running` 很重要：首个分块还在传输时，面板的开始按钮不能看起来像失效了，
    /// 否则刚派生、尚未上报的工作线程会与一次拒绝无法区分。
    #[must_use]
    pub fn starting(
        target_path: String,
        expected_bytes: Option<u64>,
        correlation_id: &str,
    ) -> Self {
        Self {
            state: DownloadState::Running,
            downloaded_bytes: "0".to_owned(),
            total_bytes: expected_bytes.map(|value| value.to_string()),
            fraction_milli: Some(0),
            target_path: Some(target_path),
            sha256: None,
            resumed_from_bytes: "0".to_owned(),
            wire_code: None,
            message: None,
            correlation_id: correlation_id.to_owned(),
        }
    }
}

/// 工作线程结束时记录的内容。
#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    /// 已安装并通过校验。
    Done {
        /// 文件落地位置。
        target_path: String,
        /// 已校验的摘要。
        sha256: String,
        /// 来自 `.part` 的字节数。
        resumed_from_bytes: u64,
    },
    /// 已停止，附带后端的错误码。
    Failed {
        /// `FetchError::wire_code()`。
        wire_code: String,
        /// 后端的消息。
        message: String,
    },
}

/// 共享的单一传输槽。
///
/// 用 `Mutex` 而非原子量，因为一次快照是若干必须相互一致的字段：某一时刻的已下载计数
/// 配另一时刻的总量，会让进度条倒退。工作线程只在写入时取锁，
/// 传输过程中从不取锁。
#[derive(Debug, Default)]
pub struct DownloadSlot {
    /// 当前快照（若已启动过）。
    status: Mutex<Option<DownloadStatus>>,
    /// 正在运行的工作线程所轮询的令牌（若有运行中的线程）。
    cancel: Mutex<Option<CancelToken>>,
    /// 是否有工作线程在运行。
    running: AtomicBool,
}

impl DownloadSlot {
    /// 一个空槽。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 是否有传输在进行。
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// 当前快照；未启动任何下载时返回空闲快照。
    ///
    /// # Panics
    ///
    /// 若先前的调用方在持锁时 panic，则此处会 panic。这不会留下写了一半的快照：
    /// 每个写入方都在一次赋值中替换整个 `Option`。
    #[must_use]
    pub fn snapshot(&self, correlation_id: &str) -> DownloadStatus {
        let guard = self.status.lock().expect("download status lock");
        match guard.as_ref() {
            Some(status) => {
                let mut status = status.clone();
                status.correlation_id = correlation_id.to_owned();
                status
            }
            None => DownloadStatus::idle(correlation_id),
        }
    }

    /// 触发取消令牌（若存在），并在触发后返回快照。
    ///
    /// 只有在传输运行时才把状态强制为 `Cancelled`：取消一个已完成或空闲的
    /// 下载不得把 `Done` 改写为 `Cancelled`。
    pub fn cancel(&self, correlation_id: &str) -> DownloadStatus {
        if let Some(token) = self.cancel.lock().expect("cancel lock").as_ref() {
            token.fire();
        }
        if self.is_running()
            && let Some(status) = self.status.lock().expect("status lock").as_mut()
        {
            status.state = DownloadState::Cancelled;
        }
        self.snapshot(correlation_id)
    }

    /// 为一次传输预留该槽；若已有传输在运行则返回 `None`。
    ///
    /// 用 `compare_exchange` 而非先加载再存储：两个调用方可能同时到达，而两个
    /// 工作线程写同一个文件正是单一槽规则要防止的损坏。
    pub fn begin(&self, first: DownloadStatus) -> Option<CancelToken> {
        if self
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return None;
        }
        let token = CancelToken::new();
        *self.cancel.lock().expect("cancel lock") = Some(token.clone());
        *self.status.lock().expect("status lock") = Some(first);
        Some(token)
    }

    /// 记录来自工作线程的一次进度上报。
    fn record_progress(&self, progress: FetchProgress) {
        // 先绑定守卫：在 `let ... else` 里写 `lock().expect(..).as_mut()` 会在该语句结束时
        // 丢弃临时守卫，于是它交出的借用会活得更久。
        // 给守卫命名可以让它存活于整个函数体。
        let mut guard = self.status.lock().expect("status lock");
        let Some(status) = guard.as_mut() else {
            return;
        };
        // 取消之后仍在上报进度的工作线程不得让 `Running` 复活。
        if status.state != DownloadState::Running {
            return;
        }
        status.downloaded_bytes = progress.downloaded_bytes.to_string();
        status.total_bytes = progress.total_bytes.map(|value| value.to_string());
        status.fraction_milli = progress.fraction_milli();
        status.resumed_from_bytes = progress.resumed_from_bytes.to_string();
    }

    /// 记录工作线程的结果并释放该槽。
    fn finish(&self, outcome: Outcome) {
        if let Some(status) = self.status.lock().expect("status lock").as_mut() {
            match outcome {
                Outcome::Done {
                    target_path,
                    sha256,
                    resumed_from_bytes,
                } => {
                    status.state = DownloadState::Done;
                    status.target_path = Some(target_path);
                    status.sha256 = Some(sha256);
                    status.resumed_from_bytes = resumed_from_bytes.to_string();
                    // 文件已通过校验，因此无论预期值如何它都是完整的。
                    status.fraction_milli = Some(1_000);
                }
                Outcome::Failed { wire_code, message } => {
                    status.state = DownloadState::Failed;
                    status.wire_code = Some(wire_code);
                    status.message = Some(message);
                }
            }
        }
        self.running.store(false, Ordering::SeqCst);
        // 丢弃令牌能让下一次取消在新传输上变成空操作，而非触发一个
        // 无人监听的令牌。
        *self.cancel.lock().expect("cancel lock") = None;
    }
}

/// 在工作线程上启动一次传输并返回首个快照；若已有传输在运行则返回 `None`。
///
/// 工作线程拥有自己的请求，因此该线程比启动它的调用活得更久，而槽是
/// 双方便唯一共享的东西。
pub fn start(
    slot: Arc<DownloadSlot>,
    url: String,
    target_path: PathBuf,
    expected: ExpectedModelFile,
    correlation_id: &str,
) -> Option<DownloadStatus> {
    let expected_bytes = expected.size_bytes;
    let first = DownloadStatus::starting(
        target_path.to_string_lossy().into_owned(),
        expected_bytes,
        correlation_id,
    );
    let token = slot.begin(first.clone())?;

    let worker_slot = Arc::clone(&slot);
    std::thread::spawn(move || {
        let request = FetchRequest::new(url, target_path, expected);
        // 每次传输用一个客户端，而非跨传输共享一个：`ModelFetcher` 拥有自己的
        // 连接池和空间探测，且一个构建客户端失败的下载不得
        // 给下一次尝试留下半配置的客户端。
        let fetcher = match ModelFetcher::new() {
            Ok(fetcher) => fetcher,
            Err(error) => {
                worker_slot.finish(Outcome::Failed {
                    wire_code: error.wire_code().to_owned(),
                    message: error.to_string(),
                });
                return;
            }
        };
        let mut on_progress = |progress: FetchProgress| {
            worker_slot.record_progress(progress);
        };
        match fetcher.fetch(&request, &token, &mut on_progress) {
            Ok(done) => worker_slot.finish(Outcome::Done {
                target_path: done.target_path.to_string_lossy().into_owned(),
                sha256: done.sha256,
                resumed_from_bytes: done.resumed_from_bytes,
            }),
            Err(error) => worker_slot.finish(Outcome::Failed {
                wire_code: error.wire_code().to_owned(),
                message: error.to_string(),
            }),
        }
    });

    Some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_untouched_slot_reports_idle_with_zeros_not_missing_fields() {
        let slot = DownloadSlot::new();
        let status = slot.snapshot("corr-1");
        assert_eq!(status.state, DownloadState::Idle);
        assert_eq!(status.downloaded_bytes, "0");
        assert_eq!(status.resumed_from_bytes, "0");
        assert_eq!(status.correlation_id, "corr-1");
        assert!(status.total_bytes.is_none());
        assert!(status.wire_code.is_none());
    }

    #[test]
    fn a_second_start_is_refused_while_one_runs() {
        let slot = DownloadSlot::new();
        assert!(
            slot.begin(DownloadStatus::starting("a".to_owned(), Some(10), "c1"))
                .is_some()
        );
        assert!(
            slot.begin(DownloadStatus::starting("b".to_owned(), Some(10), "c2"))
                .is_none(),
            "the second is refused, not queued"
        );
        assert!(slot.is_running());
    }

    #[test]
    fn progress_is_recorded_as_decimal_strings_and_thousandths() {
        let slot = DownloadSlot::new();
        let _ = slot.begin(DownloadStatus::starting("t".to_owned(), Some(1_000), "c"));
        slot.record_progress(FetchProgress {
            downloaded_bytes: 250,
            total_bytes: Some(1_000),
            resumed_from_bytes: 0,
        });
        let status = slot.snapshot("c");
        assert_eq!(status.downloaded_bytes, "250");
        assert_eq!(status.total_bytes.as_deref(), Some("1000"));
        assert_eq!(status.fraction_milli, Some(250));
    }

    #[test]
    fn finishing_frees_the_slot_so_a_new_transfer_can_start() {
        let slot = DownloadSlot::new();
        let _ = slot.begin(DownloadStatus::starting("t".to_owned(), Some(1), "c"));
        slot.finish(Outcome::Done {
            target_path: "t".to_owned(),
            sha256: "a".repeat(64),
            resumed_from_bytes: 0,
        });
        assert!(!slot.is_running());
        assert!(
            slot.begin(DownloadStatus::starting("u".to_owned(), Some(1), "c2"))
                .is_some(),
            "a finished transfer must not block the next one"
        );
    }

    #[test]
    fn a_failure_carries_the_backends_own_code() {
        let slot = DownloadSlot::new();
        let _ = slot.begin(DownloadStatus::starting("t".to_owned(), Some(1), "c"));
        slot.finish(Outcome::Failed {
            wire_code: model_client::fetch::CODE_TIMEOUT.to_owned(),
            message: "the body stalled".to_owned(),
        });
        let status = slot.snapshot("c");
        assert_eq!(status.state, DownloadState::Failed);
        assert_eq!(status.wire_code.as_deref(), Some("timeout"));
        assert_eq!(status.message.as_deref(), Some("the body stalled"));
    }

    #[test]
    fn progress_arriving_after_a_cancel_does_not_resurrect_running() {
        let slot = DownloadSlot::new();
        let _ = slot.begin(DownloadStatus::starting("t".to_owned(), Some(1_000), "c"));
        assert_eq!(slot.cancel("c").state, DownloadState::Cancelled);
        slot.record_progress(FetchProgress {
            downloaded_bytes: 500,
            total_bytes: Some(1_000),
            resumed_from_bytes: 0,
        });
        assert_eq!(slot.snapshot("c").state, DownloadState::Cancelled);
    }

    #[test]
    fn cancelling_when_nothing_runs_does_not_invent_a_state() {
        let slot = DownloadSlot::new();
        assert_eq!(slot.cancel("c").state, DownloadState::Idle);
    }

    #[test]
    fn a_done_file_reads_as_complete_even_without_an_expectation() {
        let slot = DownloadSlot::new();
        let _ = slot.begin(DownloadStatus::starting("t".to_owned(), None, "c"));
        slot.finish(Outcome::Done {
            target_path: "t".to_owned(),
            sha256: "b".repeat(64),
            resumed_from_bytes: 7,
        });
        let status = slot.snapshot("c");
        assert_eq!(status.fraction_milli, Some(1_000));
        assert_eq!(status.resumed_from_bytes, "7");
        assert_eq!(status.sha256.as_deref(), Some("b".repeat(64).as_str()));
    }

    #[test]
    fn the_state_words_are_the_ones_the_panel_switches_on() {
        assert_eq!(DownloadState::Idle.as_str(), "idle");
        assert_eq!(DownloadState::Running.as_str(), "running");
        assert_eq!(DownloadState::Done.as_str(), "done");
        assert_eq!(DownloadState::Failed.as_str(), "failed");
        assert_eq!(DownloadState::Cancelled.as_str(), "cancelled");
    }
}
