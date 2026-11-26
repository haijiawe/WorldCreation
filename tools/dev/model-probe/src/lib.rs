//! `model-probe`: how long does one proposal actually take on *this* machine?
//!
//! The tool exists to answer one question with a measurement instead of a guess:
//! when the world asks the model for a proposal, what are the P50 and P95
//! per-proposal latencies through the real [`model_client::ModelPort`] channel,
//! and does that clear the P5 budget of docs/10 §5 (`P95 ≤ 2000 ms`, over at
//! least 100 calls)?
//!
//! Its second job is to stop P5 from being quoted as a single number. P5 is judged
//! per tier — the local CPU tier and the hosted/cloud tier are different
//! machines with different latency, and §8 measured the CPU tier at 2138 ms,
//! which does not meet 2000 ms. Every report therefore carries both
//! `p5_cpu_ok` and `p5_cloud_ok`, says which tier this run actually measured,
//! and prints one honest sentence about the tier it did *not* measure.
//!
//! Design rules this crate holds itself to:
//!
//! * **No HTTP here.** Every call goes through `model-client`'s `ModelPort`; the
//!   probe never learns what a socket is. That is also what makes the whole test
//!   suite runnable against [`model_client::mock::MockModelPort`].
//! * **The clock measures, it does not report.** Latencies come from
//!   [`std::time::Instant`] around each call and feed the percentile arithmetic
//!   only. No reading of the wall clock is ever written into a result field; the
//!   report's `generated_at_tick` is `null`, because this tool has no world tick.
//! * **The key never lands in an artifact.** The API key is read from
//!   [`API_KEY_ENV`] and only a boolean (`api_key_present`) reaches the report;
//!   every error detail is run through [`redact`] first.
//!
//! Usage and the exact output schema are in `README.md`.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod app;
mod cli;
mod error;
mod provider;
mod redact;
mod report;
mod runner;
mod stats;

pub use app::{Environment, run};
pub use cli::USAGE_TEXT;
pub use provider::API_KEY_ENV;
