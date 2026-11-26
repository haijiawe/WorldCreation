//! The one dedicated thread that owns a `tokio` runtime (§4.6).
//!
//! The whole workspace is synchronous and deterministic. The only asynchronous thing
//! in it is the call out to a model backend, and it lives here: one OS thread, named
//! [`AI_THREAD_NAME`], which builds a current-thread runtime and then drives it from a
//! single inbox channel.
//!
//! Two properties are load-bearing and both are enforced by this module's shape:
//!
//! - **The runtime is never built anywhere else.** [`AiThread::spawn`] is the only
//!   place a `tokio` runtime is created in `app-api`, and `pump_ai` only ever talks to
//!   an already-running [`AiThread`]. A runtime cannot be constructed lazily on the
//!   tick path because the tick path has no constructor to call.
//! - **Nobody waits on this thread.** Answers travel back over a `std::sync::mpsc`
//!   channel that the tick path only ever polls with `try_recv`; the simulation thread
//!   hands work *in* with a non-blocking send. A backend that never answers therefore
//!   parks one task on this thread and changes nothing about the tick rate.

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use model_client::{CancelToken, ModelError, ModelPort, ModelRequest, ModelResponse};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::pump::AiContext;

/// The thread name, so a test (or a stack dump) can tell the AI thread apart.
pub(crate) const AI_THREAD_NAME: &str = "studio-ai-runtime";

/// One finished model call, on its way back to the tick path.
///
/// It carries the [`AiContext`] the request was planned from, because the reply is only
/// meaningful next to the context it answers: the proposal it turns into must be built
/// from *that* view, not from whatever the world looks like when the answer is drained.
#[derive(Debug)]
pub(crate) struct AiEvent {
    /// The context the request was planned from.
    pub(crate) context: AiContext,
    /// The queue's correlation id for the request.
    pub(crate) request_id: String,
    /// The backend's answer, or why there is none.
    pub(crate) result: Result<ModelResponse, ModelError>,
}

/// What the tick path hands to the AI thread.
///
/// The request and the context are boxed: a [`ModelRequest`] carries the whole prompt
/// and the [`AiContext`] the whole view, and a `Shutdown` command must not have to
/// reserve room for either.
enum Command {
    /// Run one model call and report it on the events channel.
    Complete {
        port: Arc<dyn ModelPort>,
        request: Box<ModelRequest>,
        context: Box<AiContext>,
        timeout_ms: u64,
    },
    /// Stop the loop and let the thread end.
    Shutdown,
}

/// The handle to the AI thread.
///
/// Dropping it (or calling [`Self::shutdown`]) stops the thread; the runtime is dropped
/// with it, which is also what cancels any task that is still parked on a slow backend.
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
    /// Builds the runtime and starts the thread that drives it.
    ///
    /// The runtime is built *here*, on the caller's thread, and then moved into the new
    /// thread. Building it eagerly rather than inside the thread is deliberate: it makes
    /// a runtime that cannot be built an error the caller can report, instead of a
    /// failure that only shows up as a mysteriously silent pump later.
    ///
    /// # Errors
    ///
    /// Returns a human-readable reason when the runtime cannot be built or the thread
    /// cannot be spawned. Both are fatal for the AI layer, never for the simulation.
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

    /// Hands one model call to the thread. Never blocks.
    ///
    /// Returns `false` when the thread is gone, so the caller can count a failure
    /// instead of silently losing a planned request.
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

    /// Stops the thread and waits for it to end.
    ///
    /// This is the one place that joins the AI thread, and it is only ever reached from
    /// shutdown (a `Drop`), never from `pump_ai`: waiting for the thread to stop is
    /// resource cleanup, not a tick-path wait on a model.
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

/// The thread body: drive the runtime until the inbox closes.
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
                    // One task per request: a backend that never answers parks only
                    // this task, and the timeout still fires, so a stuck call cannot
                    // wedge the thread for the next request either.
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

/// What one model call produced, before it is paired back up with its context.
struct Answer {
    request_id: String,
    result: Result<ModelResponse, ModelError>,
}

/// Runs one model call under a deadline, turning every way it can fail into a
/// [`ModelError`].
///
/// The inner spawn matters: `ModelPort::complete` is caller-supplied, and a port that
/// panics would otherwise take the task down with a join error the tick path never sees.
/// Awaiting its `JoinHandle` converts a panic into `MODEL_UNAVAILABLE` — the arm that
/// makes the caller fall back to a local proposal — instead of losing the request.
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
