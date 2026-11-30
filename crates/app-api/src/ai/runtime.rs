//! 拥有一个 `tokio` runtime 的那一条专用线程（§4.6）。
//!
//! 整个工作区都是同步且确定性的。其中唯一异步的东西
//! 是对模型后端的调用，它住在这里：一个名为
//! [`AI_THREAD_NAME`] 的 OS 线程，它构建一个 current-thread runtime，然后
//! 从单一的 inbox 通道驱动它。
//!
//! 两条性质是承重的，且都由本模块的形状强制执行：
//!
//! - **runtime 绝不在别处构建。** [`AiThread::spawn`] 是
//!   `app-api` 中创建 `tokio` runtime 的唯一地方，而 `pump_ai` 只与一个
//!   已经在运行的 [`AiThread`] 对话。runtime 无法在
//!   tick 路径上被惰性构造，因为 tick 路径没有可调用的构造函数。
//! - **没有人等待这条线程。** 答案经由一个 `std::sync::mpsc`
//!   通道返回，tick 路径只用 `try_recv` 轮询它；模拟线程
//!   以非阻塞发送把工作*交入*。因此一个从不作答的后端
//!   只会在这条线程上停放一个任务，完全不改变 tick 速率。

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use model_client::{CancelToken, ModelError, ModelPort, ModelRequest, ModelResponse};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::pump::AiContext;

/// 线程名，使测试（或栈转储）能辨认出 AI 线程。
pub(crate) const AI_THREAD_NAME: &str = "studio-ai-runtime";

/// 一次已完成的模型调用，正在返回 tick 路径的途中。
///
/// 它携带请求据以规划的 [`AiContext`]，因为回复只有在
/// 与它所回答的上下文并置时才有意义：它要变成的 proposal 必须从
/// *那个*视图构建，而不是从答案被取出时世界恰好长什么样。
#[derive(Debug)]
pub(crate) struct AiEvent {
    /// 请求据以规划的上下文。
    pub(crate) context: AiContext,
    /// 队列为该请求给出的关联 id。
    pub(crate) request_id: String,
    /// 后端的答案，或者没有答案的原因。
    pub(crate) result: Result<ModelResponse, ModelError>,
}

/// tick 路径交给 AI 线程的东西。
///
/// 请求与上下文都被装箱：[`ModelRequest`] 携带整个 prompt，
/// [`AiContext`] 携带整个视图，而一条 `Shutdown` 命令不该
/// 为它们中的任何一个预留空间。
enum Command {
    /// 运行一次模型调用，并在事件通道上报告它。
    Complete {
        port: Arc<dyn ModelPort>,
        request: Box<ModelRequest>,
        context: Box<AiContext>,
        timeout_ms: u64,
    },
    /// 停止循环并让线程结束。
    Shutdown,
}

/// AI 线程的句柄。
///
/// 丢弃它（或调用 [`Self::shutdown`]）会停止该线程；runtime 随之
/// 被丢弃，这也正是取消任何仍停放在慢后端上的任务的方式。
pub(crate) struct AiThread {
    commands: UnboundedSender<Command>,
    thread: Option<thread::JoinHandle<()>>,
}

impl fmt::Debug for AiThread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiThread")
            .field("thread", &AI_THREAD_NAME)
            .finish_non_exhaustive()
    }
}

impl AiThread {
    /// 构建 runtime 并启动驱动它的线程。
    ///
    /// runtime 在调用方的线程上*此处*构建，然后被移入新线程。
    /// 刻意提前构建、而不是在线程内部构建：这让一个无法构建的
    /// runtime 成为调用方可以上报的错误，而不是一种
    /// 只表现为 pump 神秘沉默的失败。
    ///
    /// # Errors
    ///
    /// 当 runtime 无法构建或线程无法启动时返回人类可读的原因。
    /// 两者对 AI 层都是致命的，对模拟则从不是。
    pub(crate) fn spawn() -> Result<(Self, Receiver<AiEvent>), String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| format!("cannot build the ai runtime: {error}"))?;

        let (commands, inbox) = unbounded_channel();
        let (events, outbox) = mpsc::channel();

        let thread = thread::Builder::new()
            .name(AI_THREAD_NAME.to_owned())
            .spawn(move || run(runtime, inbox, events))
            .map_err(|error| format!("cannot spawn the ai runtime thread: {error}"))?;

        Ok((
            Self {
                commands,
                thread: Some(thread),
            },
            outbox,
        ))
    }

    /// 把一次模型调用交给该线程。永不阻塞。
    ///
    /// 线程已消失时返回 `false`，使调用方可以计入一次失败，
    /// 而不是静默丢失一个已规划的请求。
    pub(crate) fn complete(
        &self,
        port: Arc<dyn ModelPort>,
        request: ModelRequest,
        context: AiContext,
        timeout_ms: u64,
    ) -> bool {
        self.commands
            .send(Command::Complete {
                port,
                request: Box::new(request),
                context: Box::new(context),
                timeout_ms,
            })
            .is_ok()
    }

    /// 停止该线程并等待它结束。
    ///
    /// 这是唯一 join AI 线程的地方，且只会从 shutdown（一个 `Drop`）
    /// 到达，绝不从 `pump_ai` 到达：等待线程停止是
    /// 资源清理，而不是 tick 路径对模型的等待。
    pub(crate) fn shutdown(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for AiThread {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// 线程主体：驱动 runtime 直到 inbox 关闭。
fn run(runtime: Runtime, mut inbox: UnboundedReceiver<Command>, events: Sender<AiEvent>) {
    runtime.block_on(async move {
        while let Some(command) = inbox.recv().await {
            match command {
                Command::Shutdown => break,
                Command::Complete {
                    port,
                    request,
                    context,
                    timeout_ms,
                } => {
                    let events = events.clone();
                    // 每个请求一个任务：一个从不作答的后端只停放
                    // 这个任务，超时仍然会触发，因此一次卡住的调用
                    // 也无法让线程卡住之后的请求。
                    tokio::spawn(async move {
                        let answer = complete_one(port, *request, timeout_ms).await;
                        let _ = events.send(AiEvent {
                            context: *context,
                            request_id: answer.request_id,
                            result: answer.result,
                        });
                    });
                }
            }
        }
    });
}

/// 一次模型调用产出了什么，在它与上下文重新配对之前。
struct Answer {
    request_id: String,
    result: Result<ModelResponse, ModelError>,
}

/// 在截止时间内运行一次模型调用，把它可能失败的每一种方式
/// [`ModelError`].
///
/// 内部的 spawn 很关键：`ModelPort::complete` 由调用方提供，一个会
/// panic 的 port 否则会以 tick 路径永远看不到的 join 错误带下任务。
/// 等待它的 `JoinHandle` 把 panic 转换为 `MODEL_UNAVAILABLE`——正是那个分支
/// 让调用方回退到本地 proposal——而不是丢掉这个请求。
async fn complete_one(port: Arc<dyn ModelPort>, request: ModelRequest, timeout_ms: u64) -> Answer {
    let request_id = request.request_id.clone();
    let call = tokio::spawn(async move {
        let cancel = CancelToken::new();
        tokio::time::timeout(
            Duration::from_millis(timeout_ms),
            port.complete(request, cancel),
        )
        .await
    });

    let result = match call.await {
        Ok(Ok(Ok(response))) => Ok(response),
        Ok(Ok(Err(error))) => Err(error),
        Ok(Err(failure)) => Err(ModelError::Unavailable {
            detail: format!("the model call failed: {failure}"),
        }),
        Err(_elapsed) => Err(ModelError::Timeout {
            limit_ms: timeout_ms,
        }),
    };

    Answer { request_id, result }
}
