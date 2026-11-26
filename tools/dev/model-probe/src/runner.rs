//! The measurement loop: build one proposal request per sample, time it, record it.
//!
//! Everything here goes through [`ModelPort`], so the same loop drives a real
//! `llama-server`, the hosted adapter, or a scripted mock in the tests. The probe
//! has no HTTP client of its own and never learns a socket exists.
//!
//! Concurrency is **batched, not unlimited**: `--concurrency N` sends at most N
//! calls before joining them, and only then starts the next batch. That keeps the
//! memory (and the server's queue) bounded and makes the report's arithmetic mean
//! something — a run with unbounded fan-out measures the queue, not the model.

use std::sync::Arc;
use std::time::{Duration, Instant};

use model_client::{
    CancelToken, ChatMessage, ChatRole, JsonSchemaSpec, ModelError, ModelPort, ModelRequest,
    ModelResponse, Sampling,
};
use tokio::runtime::Runtime;

use crate::redact::Redactor;
use crate::report::{Outcome, RequestRecord, RunSpec};

/// What the simulated inhabitant is asked for: one action, as one JSON object.
///
/// The shape mirrors what `world-ai` asks for in production, so the probe
/// exercises the same constrained-decoding path (§8 measured 45 prompt + 16
/// completion tokens; this prompt is deliberately of that order).
pub(crate) const SYSTEM_PROMPT: &str = "You propose exactly one action for a simulated \
inhabitant. Reply with one JSON object and nothing else: \
{\"intent\": one of \"idle\", \"forage\", \"rest\", \"move\", \"socialize\"}.";

/// The one fixed situation every sample is measured against.
pub(crate) const USER_PROMPT: &str = "Inhabitant: Ada, a forager standing in a birch \
grove at dawn, hunger rising, no danger nearby. Propose her next action.";

/// Upper bound on generated tokens: a proposal is short, and a runaway reply
/// should fail fast instead of eating the deadline.
pub(crate) const MAX_TOKENS: u32 = 64;

/// The JSON schema every measured request carries.
///
/// It is the production path's constrained decoding, reduced to one enum: a probe
/// that measured unconstrained text generation would not be measuring what the
/// world pays for a proposal.
pub(crate) fn probe_schema() -> JsonSchemaSpec {
    JsonSchemaSpec {
        name: String::from("probe_action"),
        schema: serde_json::json!({
            "type": "object",
            "properties": {
                "intent": {
                    "type": "string",
                    "enum": ["idle", "forage", "rest", "move", "socialize"]
                }
            },
            "required": ["intent"],
            "additionalProperties": false
        }),
        strict: true,
    }
}

/// Sends `spec.requests` proposals through `port` and records each one.
///
/// `runtime` is the probe's own minimal runtime: `ModelPort::complete` is async
/// and this tool is a synchronous one-shot CLI. Each call is wrapped in its own
/// task so a batch can be in flight at once; `Instant` is read around the call,
/// and that reading only ever feeds the statistics (never a result field).
pub(crate) fn measure(
    port: &Arc<dyn ModelPort>,
    spec: &RunSpec,
    runtime: &Runtime,
    redactor: &Redactor,
) -> Vec<RequestRecord> {
    let batch_size = usize::try_from(spec.concurrency.max(1)).unwrap_or(1);
    let indices: Vec<u32> = (1..=spec.requests).collect();
    let mut records = Vec::with_capacity(indices.len());

    for batch in indices.chunks(batch_size) {
        let mut in_flight = Vec::with_capacity(batch.len());
        for &index in batch {
            let request = build_request(index, spec);
            let port = Arc::clone(port);
            let handle = runtime.spawn(async move {
                let started = Instant::now();
                let outcome = port.complete(request, CancelToken::new()).await;
                (started.elapsed(), outcome)
            });
            in_flight.push((index, handle));
        }
        for (index, handle) in in_flight {
            let (elapsed, outcome) = match runtime.block_on(handle) {
                Ok(pair) => pair,
                Err(join_error) => (
                    // The task itself died (it panicked): still one failed sample,
                    // never a silent gap in the sequence.
                    Duration::ZERO,
                    Err(ModelError::Unavailable {
                        detail: format!("the probe task could not be joined: {join_error}"),
                    }),
                ),
            };
            records.push(record(index, elapsed, outcome, redactor));
        }
    }
    records
}

/// Builds the request for sample `index` (1-based).
pub(crate) fn build_request(index: u32, spec: &RunSpec) -> ModelRequest {
    ModelRequest {
        request_id: request_id(index),
        model: spec.model.clone(),
        messages: vec![
            ChatMessage {
                role: ChatRole::System,
                content: String::from(SYSTEM_PROMPT),
            },
            ChatMessage {
                role: ChatRole::User,
                content: String::from(USER_PROMPT),
            },
        ],
        sampling: Sampling::greedy(MAX_TOKENS),
        json_schema: Some(probe_schema()),
        // 0 means "use the port's own default"; the run's `--timeout-ms` is applied
        // as the port's deadline cap at construction time.
        timeout_ms: 0,
        priority: 0,
        metadata: std::collections::BTreeMap::new(),
    }
}

/// The stable id of sample `index`, also echoed into the report.
pub(crate) fn request_id(index: u32) -> String {
    format!("probe-{index:04}")
}

/// Turns one finished call into a [`RequestRecord`].
///
/// An empty completion is a **successful** HTTP exchange with useless content —
/// the silent failure §8 warns about — so it becomes its own flag rather than a
/// failure: `empty_completion_count` is reported, and the P5 verdict refuses to
/// pass a run that has any.
fn record(
    index: u32,
    elapsed: Duration,
    outcome: Result<ModelResponse, ModelError>,
    redactor: &Redactor,
) -> RequestRecord {
    let latency_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
    match outcome {
        Ok(response) => RequestRecord {
            index,
            request_id: request_id(index),
            latency_ms,
            outcome: Outcome::Ok {
                usage: response.usage,
                finish: response.finish,
                text_bytes: response.text.len(),
                empty_completion: response.text.trim().is_empty(),
            },
        },
        Err(error) => RequestRecord {
            index,
            request_id: request_id(index),
            latency_ms,
            outcome: Outcome::Failed {
                code: error.code().to_string(),
                // Details quote URLs and headers: this is the one place a secret
                // could reach an artifact, so it is scrubbed as it is recorded.
                detail: redactor.redact(&error.to_string()),
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::Provider;
    use crate::report::RunSpec;

    fn spec() -> RunSpec {
        RunSpec {
            provider: Provider::Llama,
            base_url: String::from("http://127.0.0.1:18080"),
            display_base_url: String::from("http://127.0.0.1:18080"),
            model: String::from("llama-3.2-1b-instruct-q8_0"),
            requests: 3,
            concurrency: 1,
            timeout_ms: 20_000,
            warmup_requests: 0,
            api_key_present: false,
        }
    }

    #[test]
    fn every_request_carries_the_fixed_proposal_shape() {
        let request = build_request(7, &spec());
        assert_eq!(request.request_id, "probe-0007");
        assert_eq!(request.model, "llama-3.2-1b-instruct-q8_0");
        assert_eq!(
            request.messages.len(),
            2,
            "one system prompt, one situation"
        );
        assert!(
            request.json_schema.is_some(),
            "production proposals are constrained"
        );
        assert_eq!(request.sampling.max_tokens, MAX_TOKENS);
        assert_eq!(
            request.timeout_ms, 0,
            "the deadline cap comes from the port"
        );
    }

    #[test]
    fn a_failed_call_records_its_code_and_a_redacted_detail() {
        let redactor = Redactor::new(Some("probe-secret"));
        let record = record(
            1,
            Duration::from_millis(12),
            Err(ModelError::Http {
                status: 500,
                detail: String::from("boom at http://alice:probe-secret@127.0.0.1:18080"),
            }),
            &redactor,
        );
        assert_eq!(record.latency_ms, 12);
        match record.outcome {
            Outcome::Failed { code, detail } => {
                assert_eq!(code, "MODEL_HTTP");
                assert!(!detail.contains("probe-secret"), "{detail}");
                assert!(!detail.contains("alice"), "{detail}");
            }
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn an_empty_reply_is_recorded_as_an_empty_completion_not_a_failure() {
        let redactor = Redactor::default();
        let record = record(
            1,
            Duration::from_millis(3),
            Ok(ModelResponse {
                request_id: String::from("probe-0001"),
                text: String::from("   "),
                usage: Default::default(),
                finish: model_client::FinishReason::Stop,
                model_id: String::from("m"),
                config_id: String::from("m@local"),
                latency: Default::default(),
            }),
            &redactor,
        );
        match record.outcome {
            Outcome::Ok {
                empty_completion,
                text_bytes,
                ..
            } => {
                assert!(empty_completion);
                assert_eq!(text_bytes, 3);
            }
            other => panic!("expected an ok record, got {other:?}"),
        }
    }
}
