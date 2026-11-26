//! 把模型的回复变成一份世界「可以接受也可以拒绝」的 proposal。
//!
//! 本 crate **同步、确定、无 IO**：它从不等待 future，从不触碰网络，也从不读时钟；运行时由
//! `app-api` 持有，由它把已经收完的 [`model_client::ModelResponse`] 交进来。
//!
//! 为什么要与 `world-sim` 分开：模型变慢、死掉或在说谎时，世界必须继续推进 tick。凡是只凭
//! `(state, reply)` 就能裁决的一切都住在这里；凡是需要等待的一切都住在那一边。
//!
//! 因为依赖规则禁止 `world-ai -> world-sim`，模型看到的上下文只能是本 crate 自己的
//! [`context::ContextView`]，由调用方构建。这是刻意的：当一个 crate 连 `WorldState` 都
//! 叫不出名字时，就不可能失手把整个世界塞给模型。
//!
//! 冻结接缝见 `jobs/JOB-0005-model-sidecar/contract.md` §4.5。

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod context;
pub mod fallback;
pub mod narrative;
pub mod proposal;
pub mod queue;
pub mod status;
