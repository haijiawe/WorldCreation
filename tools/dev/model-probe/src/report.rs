//! The run's result: one record per request, one summary, and the P5 verdict.
//!
//! Both renderings — [`Report::to_json`] and [`Report::to_text`] — are produced
//! from this one struct, so they cannot disagree about a number. Everything a
//! report contains is derived from `RunSpec` (what was asked) and the captured
//! records (what happened); there is no wall-clock field anywhere, because a probe
//! run has no world tick and writing a timestamp would smuggle a non-deterministic
//! value into a document that is supposed to be reproducible.
//!
//! ## P5 is two answers, not one
//!
//! docs/10 §5's budget is `P95 ≤ 2000 ms` per proposal, but "the machine" is not
//! one machine: §8 measured a CPU-only `llama-server` at 2138 ms, and a hosted
//! endpoint answers in a fraction of that. A single boolean would have to lie
//! about one of them, so every report carries:
//!
//! * `p5_cpu_ok` — did the **local/self-hosted** tier measure at or under budget?
//! * `p5_cloud_ok` — did the **hosted** tier measure at or under budget?
//! * `p5_tier` / `p5_cpu_measured` / `p5_cloud_measured` — which one this run
//!   actually measured. The other tier's `false` means *not measured*, not
//!   *failed*; that distinction is the whole point of the split.
//! * `p5_verdict` — one honest sentence, printed in both renderings, that always
//!   names the tier this run did **not** measure.
//!
//! A tier cannot "pass" on a run that produced no successful sample, that had any
//! empty completion (an HTTP success with useless content — the silent failure
//! §8 warns about), or, per docs/10 §5, fewer than 100 successful samples; the
//! verdict says which of those applies.

use std::fmt::Write as _;

use model_client::{FinishReason, Usage};
use serde_json::{Value, json};

use crate::error::Exit;
use crate::provider::{Provider, Tier};
use crate::stats::{self, LatencyStats, P5_REQUIRED_SAMPLES, P5_THRESHOLD_MS, PERCENTILE_METHOD};

/// The `ModelError::code()` value that means "the server answered with an HTTP error".
const HTTP_ERROR_CODE: &str = "MODEL_HTTP";

/// What one invocation asked for. Everything here is caller input, not a reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunSpec {
    /// Which channel was measured.
    pub(crate) provider: Provider,
    /// The endpoint as typed, credentials included (used to open the port only).
    pub(crate) base_url: String,
    /// The endpoint with userinfo stripped — the only form a report may contain.
    pub(crate) display_base_url: String,
    /// The model id that was asked for.
    pub(crate) model: String,
    /// How many proposals were requested.
    pub(crate) requests: u32,
    /// How many were allowed in flight at once.
    pub(crate) concurrency: u32,
    /// The per-request deadline applied.
    pub(crate) timeout_ms: u64,
    /// Warm-up calls made before measuring. Always 0 — see [`crate::stats`].
    pub(crate) warmup_requests: u32,
    /// Whether an API key was present in the environment (never the key itself).
    pub(crate) api_key_present: bool,
}

/// The health answer captured once, before measuring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HealthView {
    /// Whether the endpoint reported itself ready.
    pub(crate) ready: bool,
    /// The adapter's own explanation, already redacted.
    pub(crate) detail: String,
    /// The model the endpoint says it serves, if it says.
    pub(crate) model_id: Option<String>,
    /// The context size the endpoint reports, if it reports one.
    pub(crate) context_tokens: Option<u32>,
}

/// What one sample produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// A completion came back. It may still be empty.
    Ok {
        /// Token accounting the server reported.
        usage: Usage,
        /// Why generation stopped.
        finish: FinishReason,
        /// Bytes of completion text.
        text_bytes: usize,
        /// Whether the text was blank — counted, and fatal to a P5 pass.
        empty_completion: bool,
    },
    /// The call failed; the model produced no proposal at all.
    Failed {
        /// The stable `ModelError::code()` value.
        code: String,
        /// The adapter's message, already redacted.
        detail: String,
    },
}

/// One sample: when, what, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RequestRecord {
    /// 1-based position in the run.
    pub(crate) index: u32,
    /// The stable request id (`probe-0001`).
    pub(crate) request_id: String,
    /// Wall-clock duration of the call, used for the statistics only.
    pub(crate) latency_ms: u64,
    /// How the call ended.
    pub(crate) outcome: Outcome,
}

/// The P5 verdict and the numbers behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct P5Judgement {
    /// The budget, in milliseconds.
    pub(crate) threshold_ms: u64,
    /// Which tier this run measured (`local` / `cloud`).
    pub(crate) tier: Tier,
    /// Did the local tier measure within budget, cleanly?
    pub(crate) cpu_ok: bool,
    /// Did the hosted tier measure within budget, cleanly?
    pub(crate) cloud_ok: bool,
    /// Whether the local tier was the one measured here.
    pub(crate) cpu_measured: bool,
    /// Whether the hosted tier was the one measured here.
    pub(crate) cloud_measured: bool,
    /// Whether docs/10 §5's 100-sample floor was reached.
    pub(crate) sample_sufficient: bool,
    /// One honest sentence about both tiers.
    pub(crate) verdict: String,
}

/// Everything a run produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    /// What was asked for.
    pub(crate) spec: RunSpec,
    /// The pre-run health answer.
    pub(crate) health: Option<HealthView>,
    /// One record per sample, in send order.
    pub(crate) records: Vec<RequestRecord>,
    /// The latency distribution of the successful samples.
    pub(crate) latency: LatencyStats,
    /// How many samples produced no completion.
    pub(crate) failure_count: usize,
    /// How many of those failures were HTTP-level rejections.
    pub(crate) http_error_count: usize,
    /// How many samples came back empty.
    pub(crate) empty_completion_count: usize,
    /// The P5 verdict for this run.
    pub(crate) p5: P5Judgement,
}

impl Report {
    /// Folds `records` into a report and judges P5.
    ///
    /// Pure: no clock, no I/O. Percentiles are taken over the successful samples
    /// only — a timeout has no proposal latency, and folding it in would make a
    /// sick channel look fast.
    pub(crate) fn new(
        spec: RunSpec,
        health: Option<HealthView>,
        records: Vec<RequestRecord>,
    ) -> Self {
        let mut latencies: Vec<u64> = records
            .iter()
            .filter(|record| matches!(record.outcome, Outcome::Ok { .. }))
            .map(|record| record.latency_ms)
            .collect();
        let latency = stats::summarize(&mut latencies);

        let failure_count = records
            .iter()
            .filter(|record| matches!(record.outcome, Outcome::Failed { .. }))
            .count();
        let http_error_count = records
            .iter()
            .filter(|record| match &record.outcome {
                Outcome::Failed { code, .. } => code == HTTP_ERROR_CODE,
                Outcome::Ok { .. } => false,
            })
            .count();
        let empty_completion_count = records
            .iter()
            .filter(|record| {
                matches!(
                    record.outcome,
                    Outcome::Ok {
                        empty_completion: true,
                        ..
                    }
                )
            })
            .count();

        let p5 = judge_p5(&spec, &latency, empty_completion_count);

        Self {
            spec,
            health,
            records,
            latency,
            failure_count,
            http_error_count,
            empty_completion_count,
            p5,
        }
    }

    /// How many samples were sent.
    pub(crate) fn sent_count(&self) -> usize {
        self.records.len()
    }

    /// The exit code this run earns.
    ///
    /// `1` whenever a request failed — including when every request failed: the
    /// report is still the answer to "what does this channel do", and losing it
    /// would hide the diagnosis.
    pub(crate) fn exit(&self) -> Exit {
        if self.failure_count == 0 {
            Exit::Success
        } else {
            Exit::RequestsFailed
        }
    }

    /// The machine-readable report: one JSON object.
    pub(crate) fn to_json(&self) -> Value {
        let summary = json!({
            "sent_count": self.sent_count(),
            "sample_count": self.latency.sample_count,
            "failure_count": self.failure_count,
            "p50_ms": self.latency.p50_ms,
            "p95_ms": self.latency.p95_ms,
            "min_ms": self.latency.min_ms,
            "max_ms": self.latency.max_ms,
            "empty_completion_count": self.empty_completion_count,
            "http_error_count": self.http_error_count,
        });
        let health = match &self.health {
            Some(health) => json!({
                "ready": health.ready,
                "detail": health.detail,
                "model_id": health.model_id,
                "context_tokens": health.context_tokens,
            }),
            None => Value::Null,
        };
        let requests: Vec<Value> = self.records.iter().map(record_json).collect();
        json!({
            "tool": "model-probe",
            "schema_version": 1,
            "provider": self.spec.provider.label(),
            "p5_tier": self.p5.tier.label(),
            "base_url": self.spec.display_base_url,
            "model": self.spec.model,
            // No world tick exists here, and a wall-clock reading is deliberately
            // not substituted for one: latency is the only thing the clock is for.
            "generated_at_tick": Value::Null,
            "requests": self.spec.requests,
            "concurrency": self.spec.concurrency,
            "warmup_requests": self.spec.warmup_requests,
            "timeout_ms": self.spec.timeout_ms,
            "api_key_present": self.spec.api_key_present,
            "percentile_method": PERCENTILE_METHOD,
            "health": health,
            "summary": summary,
            // Flattened for scripts that only want the judgement ...
            "p5_threshold_ms": self.p5.threshold_ms,
            "p5_cpu_ok": self.p5.cpu_ok,
            "p5_cloud_ok": self.p5.cloud_ok,
            "p5_cpu_measured": self.p5.cpu_measured,
            "p5_cloud_measured": self.p5.cloud_measured,
            "p5_sample_sufficient": self.p5.sample_sufficient,
            "p5_required_samples": P5_REQUIRED_SAMPLES,
            "p5_verdict": self.p5.verdict,
            // ... and grouped for readers who want the whole story at once.
            "p5": {
                "threshold_ms": self.p5.threshold_ms,
                "tier": self.p5.tier.label(),
                "cpu_ok": self.p5.cpu_ok,
                "cloud_ok": self.p5.cloud_ok,
                "cpu_measured": self.p5.cpu_measured,
                "cloud_measured": self.p5.cloud_measured,
                "sample_sufficient": self.p5.sample_sufficient,
                "required_samples": P5_REQUIRED_SAMPLES,
                "percentile_method": PERCENTILE_METHOD,
                "verdict": self.p5.verdict,
            },
            "requests_detail": requests,
        })
    }

    /// The human report: one line per field, then one line per sample.
    pub(crate) fn to_text(&self) -> String {
        let mut text = String::new();
        let health = match &self.health {
            Some(health) => format!(
                "ready={} detail={} model_id={} context_tokens={}",
                health.ready,
                health.detail,
                health.model_id.as_deref().unwrap_or("null"),
                health
                    .context_tokens
                    .map_or_else(|| String::from("null"), |tokens| tokens.to_string()),
            ),
            None => String::from("not probed"),
        };
        // Writing into a String cannot fail; the results are ignored on purpose.
        let _ = writeln!(text, "model-probe report");
        let _ = writeln!(
            text,
            "provider={} tier={} model={}",
            self.spec.provider.label(),
            self.p5.tier.label(),
            self.spec.model
        );
        let _ = writeln!(text, "base_url={}", self.spec.display_base_url);
        let _ = writeln!(
            text,
            "generated_at_tick=null (no world tick; the clock is only used to time requests)"
        );
        let _ = writeln!(
            text,
            "run: requests={} concurrency={} warmup_requests={} timeout_ms={} api_key_present={}",
            self.spec.requests,
            self.spec.concurrency,
            self.spec.warmup_requests,
            self.spec.timeout_ms,
            self.spec.api_key_present
        );
        let _ = writeln!(text, "health: {health}");
        let _ = writeln!(
            text,
            "summary: sent={} samples={} failures={} http_errors={} empty_completions={}",
            self.sent_count(),
            self.latency.sample_count,
            self.failure_count,
            self.http_error_count,
            self.empty_completion_count
        );
        let _ = writeln!(
            text,
            "latency_ms: p50={} p95={} min={} max={} (method={} samples={})",
            optional_ms(self.latency.p50_ms),
            optional_ms(self.latency.p95_ms),
            optional_ms(self.latency.min_ms),
            optional_ms(self.latency.max_ms),
            PERCENTILE_METHOD,
            self.latency.sample_count
        );
        let _ = writeln!(
            text,
            "p5: threshold_ms={} tier={} cpu_ok={} cloud_ok={} cpu_measured={} cloud_measured={} \
sample_sufficient={} required_samples={}",
            self.p5.threshold_ms,
            self.p5.tier.label(),
            self.p5.cpu_ok,
            self.p5.cloud_ok,
            self.p5.cpu_measured,
            self.p5.cloud_measured,
            self.p5.sample_sufficient,
            P5_REQUIRED_SAMPLES
        );
        let _ = writeln!(text, "p5_verdict: {}", self.p5.verdict);
        for record in &self.records {
            match &record.outcome {
                Outcome::Ok {
                    usage,
                    finish,
                    text_bytes,
                    empty_completion,
                } => {
                    let _ = writeln!(
                        text,
                        "request: index={} request_id={} latency_ms={} usage_prompt={} \
usage_completion={} finish_reason={} text_bytes={} empty_completion={}",
                        record.index,
                        record.request_id,
                        record.latency_ms,
                        usage.prompt_tokens,
                        usage.completion_tokens,
                        finish_label(finish),
                        text_bytes,
                        empty_completion
                    );
                }
                Outcome::Failed { code, detail } => {
                    let _ = writeln!(
                        text,
                        "request: index={} request_id={} latency_ms={} error_code={} error_detail={:?}",
                        record.index, record.request_id, record.latency_ms, code, detail
                    );
                }
            }
        }
        text
    }
}

/// Judges P5 for both tiers from the numbers of this one run.
fn judge_p5(spec: &RunSpec, latency: &LatencyStats, empty_completion_count: usize) -> P5Judgement {
    let tier = spec.provider.tier();
    let threshold_ms = P5_THRESHOLD_MS;
    let measured_within_budget = latency.p95_ms.is_some_and(|p95_ms| p95_ms <= threshold_ms);
    let clean = empty_completion_count == 0 && latency.sample_count > 0;
    let sample_sufficient = latency.sample_count >= P5_REQUIRED_SAMPLES;
    // `cpu_ok`/`cloud_ok` are the booleans a decision is made on, so they must not
    // be satisfiable by a two-request smoke run: docs/10 §5 asks for 100 samples,
    // and a percentile over fewer is not evidence. The sample count is still
    // reported on its own in `sample_sufficient`, but it also gates the verdict.
    let passes = measured_within_budget && clean && sample_sufficient;
    P5Judgement {
        threshold_ms,
        tier,
        cpu_ok: tier == Tier::Local && passes,
        cloud_ok: tier == Tier::Cloud && passes,
        cpu_measured: tier == Tier::Local,
        cloud_measured: tier == Tier::Cloud,
        sample_sufficient,
        verdict: verdict(
            tier,
            latency.p95_ms,
            latency.sample_count,
            empty_completion_count,
            threshold_ms,
            sample_sufficient,
        ),
    }
}

/// One honest sentence about this tier *and* the one that was not measured.
fn verdict(
    tier: Tier,
    p95_ms: Option<u64>,
    samples: usize,
    empty_completions: usize,
    threshold_ms: u64,
    sample_sufficient: bool,
) -> String {
    let Some(p95_ms) = p95_ms else {
        return format!(
            "{}没有成功样本，无法判定 P5；先把通道修好再测。",
            tier.zh_label()
        );
    };
    let within_budget = p95_ms <= threshold_ms;
    let mut sentence = if !within_budget {
        if tier == Tier::Local {
            format!(
                "CPU 档不满足 P5（P95 {p95_ms} ms > {threshold_ms} ms），需分档：P5 只能判给云/GPU 档，\
或为 CPU 档单独定阈值（§8 实测 2138 ms 同样不满足）。"
            )
        } else {
            format!(
                "云端档不满足 P5（P95 {p95_ms} ms > {threshold_ms} ms），需分档或先查网络/排队/超时。"
            )
        }
    } else if sample_sufficient {
        if tier == Tier::Local {
            format!(
                "{} P95 {p95_ms} ms ≤ {threshold_ms} ms：本次机器满足 P5 的本地档线。",
                tier.zh_label()
            )
        } else {
            format!(
                "{} P95 {p95_ms} ms ≤ {threshold_ms} ms：满足 P5 的云端档线。",
                tier.zh_label()
            )
        }
    } else {
        // Within budget, but not enough samples to conclude anything: the first
        // sentence must already decline to draw the conclusion, because that is
        // the sentence operators quote.
        format!(
            "{} P95 {p95_ms} ms ≤ {threshold_ms} ms，但只有 {samples} 个成功样本 < {P5_REQUIRED_SAMPLES}\
（docs/10 §5），还不足以宣称满足 P5，本次不作 P5 结论；请用 --requests {P5_REQUIRED_SAMPLES} 以上补测。",
            tier.zh_label()
        )
    };
    if !within_budget && !sample_sufficient {
        let _ = write!(
            sentence,
            " 但只有 {samples} 个成功样本 < {P5_REQUIRED_SAMPLES}（docs/10 §5），还不足以宣称满足 P5；\
请用 --requests {P5_REQUIRED_SAMPLES} 以上补测。"
        );
    }
    if empty_completions > 0 {
        let _ = write!(
            sentence,
            " 另有 {empty_completions} 次空完成（HTTP 成功但内容为空）：proposal 实际不可用，P5 不算通过。"
        );
    }
    match tier {
        Tier::Local => {
            let _ = write!(
                sentence,
                " 云端档本次未测（需 --provider anthropic），两档必须分开报。"
            );
        }
        Tier::Cloud => {
            let _ = write!(
                sentence,
                " 本地 CPU 档本次未测（需 --provider llama），两档必须分开报。"
            );
        }
    }
    sentence
}

/// One sample as a JSON object.
fn record_json(record: &RequestRecord) -> Value {
    match &record.outcome {
        Outcome::Ok {
            usage,
            finish,
            text_bytes,
            empty_completion,
        } => json!({
            "index": record.index,
            "request_id": record.request_id,
            "latency_ms": record.latency_ms,
            "usage": {
                "prompt_tokens": usage.prompt_tokens,
                "completion_tokens": usage.completion_tokens,
            },
            "finish_reason": finish_value(finish),
            "text_bytes": text_bytes,
            "empty_completion": empty_completion,
            "error": Value::Null,
        }),
        Outcome::Failed { code, detail } => json!({
            "index": record.index,
            "request_id": record.request_id,
            "latency_ms": record.latency_ms,
            "usage": Value::Null,
            "finish_reason": Value::Null,
            "text_bytes": 0,
            "empty_completion": false,
            "error": { "code": code, "detail": detail },
        }),
    }
}

/// Renders a [`FinishReason`] through serde, so a variant added by another
/// adapter (contract §4.8) is reported rather than a reason to fail a build.
fn finish_label(finish: &FinishReason) -> String {
    finish_value(finish)
        .as_str()
        .map_or_else(|| String::from("unknown"), str::to_string)
}

/// [`finish_label`] without the string conversion.
fn finish_value(finish: &FinishReason) -> Value {
    serde_json::to_value(finish).unwrap_or(Value::Null)
}

/// A millisecond count, or `null` when there is no sample.
fn optional_ms(value: Option<u64>) -> String {
    value.map_or_else(|| String::from("null"), |value| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(provider: Provider, requests: u32) -> RunSpec {
        RunSpec {
            provider,
            base_url: String::from("http://alice:probe-secret@127.0.0.1:18080"),
            display_base_url: String::from("http://127.0.0.1:18080"),
            model: String::from("llama-3.2-1b-instruct-q8_0"),
            requests,
            concurrency: 1,
            timeout_ms: 20_000,
            warmup_requests: 0,
            api_key_present: false,
        }
    }

    fn ok_record(index: u32, latency_ms: u64, text: &str) -> RequestRecord {
        RequestRecord {
            index,
            request_id: format!("probe-{index:04}"),
            latency_ms,
            outcome: Outcome::Ok {
                usage: Usage {
                    prompt_tokens: 45,
                    completion_tokens: 16,
                },
                finish: FinishReason::Stop,
                text_bytes: text.len(),
                empty_completion: text.trim().is_empty(),
            },
        }
    }

    fn failed_record(index: u32, latency_ms: u64, code: &str) -> RequestRecord {
        RequestRecord {
            index,
            request_id: format!("probe-{index:04}"),
            latency_ms,
            outcome: Outcome::Failed {
                code: String::from(code),
                detail: String::from("boom"),
            },
        }
    }

    /// `count` successful samples at `latency_ms` each.
    fn ok_records(count: u32, latency_ms: u64) -> Vec<RequestRecord> {
        (1..=count)
            .map(|index| ok_record(index, latency_ms, "{\"intent\":\"forage\"}"))
            .collect()
    }

    fn report_of(provider: Provider, records: Vec<RequestRecord>) -> Report {
        let requests = u32::try_from(records.len()).unwrap_or(0);
        Report::new(spec(provider, requests), None, records)
    }

    #[test]
    fn a_known_latency_sequence_gives_the_known_percentiles() {
        let records = vec![
            ok_record(1, 10, "{}"),
            ok_record(2, 20, "{}"),
            ok_record(3, 30, "{}"),
            ok_record(4, 40, "{}"),
        ];
        let report = report_of(Provider::Llama, records);
        assert_eq!(report.latency.p50_ms, Some(20));
        assert_eq!(report.latency.p95_ms, Some(40));
        assert_eq!(report.latency.min_ms, Some(10));
        assert_eq!(report.latency.max_ms, Some(40));
        assert_eq!(report.latency.sample_count, 4);
    }

    #[test]
    fn failures_are_counted_separately_and_never_enter_the_percentiles() {
        // One 2000 ms failure must not become the P95 of a fast channel.
        let records = vec![
            ok_record(1, 10, "{}"),
            ok_record(2, 20, "{}"),
            failed_record(3, 25_000, "MODEL_TIMEOUT"),
            failed_record(4, 12, "MODEL_HTTP"),
        ];
        let report = report_of(Provider::Llama, records);
        assert_eq!(report.latency.sample_count, 2);
        assert_eq!(report.latency.p95_ms, Some(20));
        assert_eq!(report.failure_count, 2);
        assert_eq!(
            report.http_error_count, 1,
            "only the HTTP one counts as an HTTP error"
        );
        assert_eq!(report.exit(), Exit::RequestsFailed);
    }

    #[test]
    fn a_clean_run_exits_zero() {
        let report = report_of(Provider::Llama, ok_records(3, 100));
        assert_eq!(report.exit(), Exit::Success);
        assert_eq!(report.failure_count, 0);
    }

    #[test]
    fn every_failure_still_produces_a_report_and_exit_one() {
        let records = vec![
            failed_record(1, 5, "MODEL_UNAVAILABLE"),
            failed_record(2, 5, "MODEL_UNAVAILABLE"),
        ];
        let report = report_of(Provider::Llama, records);
        assert_eq!(report.exit(), Exit::RequestsFailed);
        assert_eq!(report.latency.sample_count, 0);
        assert_eq!(report.latency.p50_ms, None);
        assert!(!report.p5.cpu_ok, "no sample cannot pass P5");
        assert!(
            report.p5.verdict.contains("没有成功样本"),
            "{}",
            report.p5.verdict
        );
    }

    #[test]
    fn empty_completions_are_counted_and_block_the_pass() {
        let records = vec![
            ok_record(1, 100, ""),
            ok_record(2, 100, "   "),
            ok_record(3, 100, "{\"intent\":\"forage\"}"),
        ];
        let report = report_of(Provider::Llama, records);
        assert_eq!(report.empty_completion_count, 2);
        assert_eq!(
            report.latency.sample_count, 3,
            "an empty completion is still a sample"
        );
        assert!(!report.p5.cpu_ok, "empty proposals do not pass P5");
        assert!(
            report.p5.verdict.contains("空完成"),
            "the verdict must say why: {}",
            report.p5.verdict
        );
    }

    #[test]
    fn the_p5_flags_are_tiered_and_the_unmeasured_tier_stays_false() {
        // A fast local run: the local tier passes, the cloud tier was not measured.
        let local = report_of(Provider::Llama, ok_records(100, 500));
        assert!(local.p5.cpu_ok);
        assert!(!local.p5.cloud_ok, "not measured is not a pass");
        assert!(local.p5.cpu_measured);
        assert!(!local.p5.cloud_measured);
        assert!(local.p5.sample_sufficient);
        assert!(
            local.p5.verdict.contains("云端档本次未测"),
            "{}",
            local.p5.verdict
        );

        // A fast hosted run: exactly the mirror image.
        let cloud = report_of(Provider::Anthropic, ok_records(100, 500));
        assert!(cloud.p5.cloud_ok);
        assert!(!cloud.p5.cpu_ok, "not measured is not a pass");
        assert!(!cloud.p5.cpu_measured);
        assert!(cloud.p5.cloud_measured);
        assert!(
            cloud.p5.verdict.contains("本地 CPU 档本次未测"),
            "{}",
            cloud.p5.verdict
        );
    }

    #[test]
    fn the_cpu_tier_over_budget_says_p5_must_be_tiered() {
        // §8's measured CPU baseline: 2138 ms per proposal, over the 2000 ms budget.
        let report = report_of(Provider::Llama, ok_records(100, 2_138));
        assert!(!report.p5.cpu_ok);
        assert!(
            report.p5.verdict.contains("需分档"),
            "{}",
            report.p5.verdict
        );
        assert!(
            report.p5.verdict.contains("2138"),
            "the verdict cites the measured baseline: {}",
            report.p5.verdict
        );
    }

    #[test]
    fn too_few_samples_are_called_out_even_when_the_latency_passes() {
        let report = report_of(Provider::Llama, ok_records(3, 100));
        // The latency is fine, but three samples cannot pass a 100-sample budget,
        // and the boolean is what a decision is made on (P1-8).
        assert!(
            !report.p5.cpu_ok,
            "3 samples must not satisfy the P5 boolean: {}",
            report.p5.verdict
        );
        assert!(!report.p5.sample_sufficient);
        assert!(
            report.p5.verdict.contains("不足以宣称满足 P5"),
            "{}",
            report.p5.verdict
        );
        assert!(
            report.p5.verdict.contains("不作 P5 结论"),
            "the first sentence must decline the conclusion: {}",
            report.p5.verdict
        );
    }

    #[test]
    fn the_json_and_the_text_render_the_same_numbers() {
        let records = vec![
            ok_record(1, 10, "{}"),
            ok_record(2, 40, "{}"),
            failed_record(3, 30, "MODEL_HTTP"),
        ];
        let report = report_of(Provider::Llama, records);
        let json = report.to_json();
        let text = report.to_text();
        assert_eq!(
            json["summary"]["p50_ms"], 10,
            "nearest-rank P50 of [10, 40]"
        );
        assert_eq!(
            json["summary"]["p95_ms"], 40,
            "nearest-rank P95 of [10, 40]"
        );
        assert!(text.contains("p50=10 p95=40"), "{text}");
        assert_eq!(json["summary"]["failure_count"], 1);
        assert!(text.contains("failures=1"), "{text}");
        assert_eq!(json["summary"]["http_error_count"], 1);
        assert!(text.contains("http_errors=1"), "{text}");
        assert_eq!(json["p5_verdict"], report.p5.verdict);
        assert!(text.contains(&format!("p5_verdict: {}", report.p5.verdict)));
        assert_eq!(json["p5_threshold_ms"], 2_000);
        assert!(text.contains("threshold_ms=2000"));
        assert_eq!(json["p5_cpu_ok"], report.p5.cpu_ok);
        assert!(text.contains(&format!("cpu_ok={}", report.p5.cpu_ok)));
    }

    #[test]
    fn the_report_field_never_carries_userinfo_or_a_wall_clock() {
        let report = report_of(Provider::Llama, ok_records(1, 100));
        let json = report.to_json();
        assert_eq!(json["base_url"], "http://127.0.0.1:18080");
        assert!(json["generated_at_tick"].is_null());
        let rendered = format!("{}{}", json, report.to_text());
        assert!(!rendered.contains("alice"), "userinfo leaked: {rendered}");
        assert!(
            !rendered.contains("probe-secret"),
            "secret leaked: {rendered}"
        );
        assert!(
            !rendered.contains("generated_at_tick=") || rendered.contains("generated_at_tick=null"),
            "the tick field must be null, not a clock reading"
        );
    }

    #[test]
    fn each_sample_reports_latency_usage_and_finish_reason() {
        let report = report_of(
            Provider::Llama,
            vec![ok_record(1, 137, "{\"intent\":\"rest\"}")],
        );
        let json = report.to_json();
        let sample = &json["requests_detail"][0];
        assert_eq!(sample["latency_ms"], 137);
        assert_eq!(sample["usage"]["prompt_tokens"], 45);
        assert_eq!(sample["usage"]["completion_tokens"], 16);
        assert_eq!(sample["finish_reason"], "stop");
        assert_eq!(sample["empty_completion"], false);
        assert!(sample["error"].is_null());
    }

    #[test]
    fn a_failed_sample_renders_nulls_where_there_is_no_measurement() {
        let report = report_of(
            Provider::Llama,
            vec![failed_record(1, 9, "MODEL_UNAVAILABLE")],
        );
        let json = report.to_json();
        let sample = &json["requests_detail"][0];
        assert_eq!(sample["latency_ms"], 9);
        assert!(sample["usage"].is_null());
        assert!(sample["finish_reason"].is_null());
        assert_eq!(sample["error"]["code"], "MODEL_UNAVAILABLE");
        let text = report.to_text();
        assert!(text.contains("error_code=MODEL_UNAVAILABLE"), "{text}");
    }
}
