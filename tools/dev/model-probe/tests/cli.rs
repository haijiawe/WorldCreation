//! Process-level tests: the contract's exit codes, streams and artifacts.
//!
//! Each test spawns the real `model-probe` binary. Nothing here needs a model, a
//! network, or an API key: the endpoint is [`support::StubServer`], a loopback
//! stand-in built from `std::net`, and the key is either absent or a made-up
//! string the test then proves never reached an output.

mod support;

use support::{MODEL_ID, Reply, Sandbox, StubServer, probe, probe_with_key};

/// `run --base-url <base> --model <model>` with `--requests <n>`, as `--json`.
fn json_args(base_url: &str, requests: &str) -> Vec<String> {
    vec![
        String::from("run"),
        String::from("--base-url"),
        String::from(base_url),
        String::from("--model"),
        String::from(MODEL_ID),
        String::from("--requests"),
        String::from(requests),
        String::from("--json"),
    ]
}

/// Borrows a `Vec<String>` as the `&[&str]` the helper takes.
fn as_args(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

#[test]
fn help_exits_zero_and_lists_the_usage_on_stdout() {
    let run = probe(&["--help"]);
    assert_eq!(
        run.code, 0,
        "help is a result, not a failure: {}",
        run.stderr
    );
    assert!(run.stdout.contains("Usage"), "{}", run.stdout);
    assert!(
        run.stdout.contains("--requests"),
        "the usage must document every option: {}",
        run.stdout
    );
    assert!(
        run.stdout.contains("P5"),
        "the usage explains the P5 judgement: {}",
        run.stdout
    );
    assert!(run.stderr.is_empty(), "help is not a diagnostic");
}

#[test]
fn no_arguments_is_a_usage_error() {
    let run = probe(&[]);
    assert_eq!(run.code, 2);
    run.assert_quiet_stdout();
    assert!(run.stderr.contains("model-probe: "), "{}", run.stderr);
}

#[test]
fn zero_requests_is_a_usage_error() {
    // The contract names this case explicitly: --requests 0 must exit 2.
    let run = probe(&[
        "run",
        "--base-url",
        "http://127.0.0.1:1",
        "--model",
        MODEL_ID,
        "--requests",
        "0",
    ]);
    assert_eq!(run.code, 2, "stderr: {}", run.stderr);
    run.assert_quiet_stdout();
    assert!(run.stderr.contains("--requests"), "{}", run.stderr);
}

#[test]
fn an_unknown_flag_is_a_usage_error() {
    let run = probe(&[
        "run",
        "--base-url",
        "http://127.0.0.1:1",
        "--model",
        MODEL_ID,
        "--warmup",
        "5",
    ]);
    assert_eq!(run.code, 2);
    run.assert_quiet_stdout();
    assert!(run.stderr.contains("--warmup"), "{}", run.stderr);
}

#[test]
fn a_missing_model_is_a_usage_error() {
    let run = probe(&["run", "--base-url", "http://127.0.0.1:1"]);
    assert_eq!(run.code, 2);
    run.assert_quiet_stdout();
    assert!(run.stderr.contains("--model"), "{}", run.stderr);
}

#[test]
fn an_unreachable_endpoint_exits_one_and_still_reports() {
    // Bind a port, then release it: nothing is listening where the probe is sent.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port should bind");
    let port = listener
        .local_addr()
        .expect("the bound address should be readable")
        .port();
    drop(listener);
    let base_url = format!("http://127.0.0.1:{port}");

    let args = json_args(&base_url, "1");
    let run = probe(&as_args(&args));
    assert_eq!(
        run.code, 1,
        "a failed request is exit 1, not 2: {}",
        run.stderr
    );
    let json = run.json();
    assert_eq!(json["summary"]["failure_count"], 1);
    assert_eq!(json["summary"]["sample_count"], 0);
    let detail = &json["requests_detail"][0];
    assert_eq!(
        detail["error"]["code"], "MODEL_UNAVAILABLE",
        "the diagnosis must survive: {detail}"
    );
    assert!(detail["usage"].is_null());
    assert!(detail["finish_reason"].is_null());
}

#[test]
fn a_stub_run_reports_every_field_the_contract_lists() {
    let stub = StubServer::start();
    let args = json_args(stub.base_url(), "3");
    let run = probe(&as_args(&args));
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let json = run.json();

    assert_eq!(json["tool"], "model-probe");
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["provider"], "llama");
    assert_eq!(json["model"], MODEL_ID);
    assert_eq!(json["base_url"], stub.base_url());
    assert!(
        json["generated_at_tick"].is_null(),
        "there is no world tick here"
    );
    assert_eq!(json["summary"]["sample_count"], 3);
    assert_eq!(json["summary"]["failure_count"], 0);
    assert_eq!(json["summary"]["empty_completion_count"], 0);
    assert_eq!(json["summary"]["http_error_count"], 0);
    assert_eq!(json["percentile_method"], "nearest_rank");
    assert_eq!(json["p5_threshold_ms"], 2000);
    // Three samples are nowhere near docs/10's 100-sample floor, so the decisive
    // boolean must stay false; the sample count says why on its own.
    assert_eq!(
        json["p5_cpu_ok"], false,
        "3 samples must not satisfy the P5 boolean"
    );
    assert_eq!(json["p5_sample_sufficient"], false);
    assert_eq!(
        json["p5_cloud_ok"], false,
        "the cloud tier was not measured"
    );
    assert_eq!(json["p5_cloud_measured"], false);
    assert!(json["health"]["ready"].as_bool().unwrap_or(false));

    // The per-request fields the contract requires: latency, usage, finish reason.
    let p50 = json["summary"]["p50_ms"].as_u64().expect("a p50 exists");
    let p95 = json["summary"]["p95_ms"].as_u64().expect("a p95 exists");
    assert!(p50 <= p95, "p50 {p50} must not exceed p95 {p95}");
    for detail in json["requests_detail"]
        .as_array()
        .expect("an array of per-request records")
    {
        assert!(detail["latency_ms"].is_u64(), "{detail}");
        assert_eq!(detail["usage"]["prompt_tokens"], 45);
        assert_eq!(detail["usage"]["completion_tokens"], 16);
        assert_eq!(detail["finish_reason"], "stop");
        assert_eq!(detail["empty_completion"], false);
        assert!(
            detail["request_id"]
                .as_str()
                .unwrap_or("")
                .starts_with("probe-")
        );
    }
}

#[test]
fn json_and_text_agree_on_the_counts() {
    // One process, one measurement. Two runs would time different calls, and the
    // verdict quotes the measured p95 — comparing those two strings was a flaky
    // test (P1-7), not a property of the tool. The text rendering and the JSON of
    // the same run are compared instead: `--json --out` writes both.
    let stub = StubServer::start();
    let sandbox = Sandbox::new();
    let out_dir = sandbox.out_dir();
    let mut args = json_args(stub.base_url(), "4");
    args.push(String::from("--out"));
    args.push(out_dir.to_string_lossy().into_owned());
    let run = probe(&as_args(&args));
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);

    let json = run.json();
    let text =
        std::fs::read_to_string(out_dir.join("report.txt")).expect("report.txt should exist");
    assert_eq!(
        json["summary"]["sample_count"], 4,
        "four requests, four samples"
    );

    let samples = json["summary"]["sample_count"]
        .as_u64()
        .expect("a sample count");
    for needle in [
        format!("samples={samples}"),
        String::from("failures=0"),
        String::from("empty_completions=0"),
        String::from("threshold_ms=2000"),
    ] {
        assert!(text.contains(&needle), "{needle} missing from:\n{text}");
    }

    // Both renderings of this one run carry the same numbers and the same verdict.
    let p50 = json["summary"]["p50_ms"].as_u64().expect("a p50");
    let p95 = json["summary"]["p95_ms"].as_u64().expect("a p95");
    assert!(text.contains(&format!("p50={p50}")), "{text}");
    assert!(text.contains(&format!("p95={p95}")), "{text}");

    let cpu_ok = json["p5_cpu_ok"].as_bool().expect("a boolean");
    assert!(
        !cpu_ok,
        "four samples cannot pass the 100-sample floor: {json}"
    );
    assert_eq!(json["p5_sample_sufficient"], false);
    assert!(text.contains(&format!("cpu_ok={cpu_ok}")), "{text}");

    let verdict = json["p5_verdict"].as_str().expect("a verdict");
    let text_verdict = text
        .lines()
        .find_map(|line| line.strip_prefix("p5_verdict: "))
        .expect("the text rendering carries the verdict");
    assert_eq!(
        text_verdict, verdict,
        "the same run must judge the same way in both renderings"
    );
    // Four samples: within budget, but below docs/10's 100-sample floor.
    assert!(
        verdict.contains("不足以宣称满足 P5"),
        "the sample-size caveat is part of honesty: {verdict}"
    );
    assert!(text.contains("不足以宣称"), "{text}");
}

#[test]
fn one_hundred_requests_reach_the_p5_sample_floor() {
    let stub = StubServer::start();
    let args = json_args(stub.base_url(), "100");
    let run = probe(&as_args(&args));
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let json = run.json();
    assert_eq!(json["summary"]["sample_count"], 100);
    assert_eq!(json["p5_sample_sufficient"], true);
    assert_eq!(json["p5_required_samples"], 100);
    assert_eq!(json["p5_cpu_ok"], true);
    let verdict = json["p5_verdict"].as_str().expect("a verdict");
    assert!(
        !verdict.contains("不足以宣称"),
        "100 samples are enough to claim the local tier: {verdict}"
    );
}

#[test]
fn the_userinfo_is_stripped_and_the_key_never_appears() {
    let stub = StubServer::start();
    let sandbox = Sandbox::new();
    let out_dir = sandbox.out_dir();
    let out = out_dir.to_string_lossy().into_owned();
    let base_url = stub.base_url_with_userinfo();

    let args = vec![
        String::from("run"),
        String::from("--base-url"),
        base_url,
        String::from("--model"),
        String::from(MODEL_ID),
        String::from("--requests"),
        String::from("2"),
        String::from("--json"),
        String::from("--out"),
        out,
    ];
    let run = probe_with_key(&as_args(&args), Some("probe-super-secret"));
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);

    let report_json =
        std::fs::read_to_string(out_dir.join("report.json")).expect("report.json should exist");
    let report_text =
        std::fs::read_to_string(out_dir.join("report.txt")).expect("report.txt should exist");
    let everything = format!("{}{}{}{}", run.stdout, run.stderr, report_json, report_text);
    for leaked in ["alice", "hunter2", "probe-super-secret"] {
        assert!(
            !everything.contains(leaked),
            "{leaked} leaked into an output or an artifact:\n{everything}"
        );
    }

    let json: serde_json::Value = serde_json::from_str(&report_json).expect("valid JSON");
    assert_eq!(
        json["base_url"],
        stub.base_url(),
        "the URL keeps its host and port"
    );
    assert_eq!(
        json["api_key_present"], true,
        "presence is reported, never the key"
    );
}

#[test]
fn a_usage_error_never_prints_the_userinfo_from_the_base_url() {
    // The refusal quotes the URL it could not use, and that URL carries creds
    // (P1-6: this path used to print them verbatim on stderr).
    let run = probe(&[
        "run",
        "--base-url",
        "ftp://alice:hunter2@127.0.0.1:18080",
        "--model",
        MODEL_ID,
        "--requests",
        "1",
    ]);
    assert_eq!(run.code, 2, "stderr: {}", run.stderr);
    run.assert_quiet_stdout();
    for leaked in ["alice", "hunter2"] {
        assert!(
            !run.stderr.contains(leaked),
            "{leaked} leaked onto stderr:\n{}",
            run.stderr
        );
    }
    assert!(
        run.stderr.contains("127.0.0.1:18080"),
        "the host and port stay readable: {}",
        run.stderr
    );
    assert!(
        run.stderr.contains("--base-url"),
        "the diagnosis survives scrubbing: {}",
        run.stderr
    );
}

#[test]
fn the_out_artifacts_are_written_and_parse() {
    let stub = StubServer::start();
    let sandbox = Sandbox::new();
    let out_dir = sandbox.out_dir().join("nested").join("run-1");
    let out = out_dir.to_string_lossy().into_owned();
    let args = vec![
        String::from("run"),
        String::from("--base-url"),
        String::from(stub.base_url()),
        String::from("--model"),
        String::from(MODEL_ID),
        String::from("--requests"),
        String::from("2"),
        String::from("--json"),
        String::from("--out"),
        out,
    ];
    let run = probe(&as_args(&args));
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    assert!(
        run.stderr.contains("report.json"),
        "the operator should learn where the artifacts went: {}",
        run.stderr
    );

    let report_json =
        std::fs::read_to_string(out_dir.join("report.json")).expect("report.json should exist");
    let report_text =
        std::fs::read_to_string(out_dir.join("report.txt")).expect("report.txt should exist");
    let json: serde_json::Value = serde_json::from_str(&report_json).expect("valid JSON");
    assert_eq!(json["summary"]["sample_count"], 2);
    assert!(report_text.contains("model-probe report"), "{report_text}");
    // The stdout rendering and the artifact are the same document.
    assert_eq!(run.json()["summary"], json["summary"]);
}

#[test]
fn generated_at_tick_is_null_and_no_clock_reading_takes_its_place() {
    let stub = StubServer::start();
    let args = json_args(stub.base_url(), "1");
    let run = probe(&as_args(&args));
    assert_eq!(run.code, 0, "stderr: {}", run.stderr);
    let json = run.json();
    assert!(json["generated_at_tick"].is_null());
    let text_run = probe(&[
        "run",
        "--base-url",
        stub.base_url(),
        "--model",
        MODEL_ID,
        "--requests",
        "1",
    ]);
    assert!(
        text_run.stdout.contains("generated_at_tick=null"),
        "{}",
        text_run.stdout
    );
}

#[test]
fn the_hosted_provider_without_a_key_exits_two() {
    // No key means nothing can be measured, so this is exit 2, not 30 failures.
    let run = probe(&[
        "run",
        "--base-url",
        "https://api.anthropic.com",
        "--model",
        "claude-sonnet-4-5",
        "--provider",
        "anthropic",
        "--requests",
        "1",
    ]);
    assert_eq!(run.code, 2, "stderr: {}", run.stderr);
    run.assert_quiet_stdout();
    assert!(
        run.stderr.contains(support::API_KEY_ENV),
        "the error must name the variable: {}",
        run.stderr
    );
}

#[test]
fn an_http_error_is_counted_and_still_reported() {
    let stub = StubServer::start_with(Reply::HttpError);
    let args = json_args(stub.base_url(), "2");
    let run = probe(&as_args(&args));
    assert_eq!(run.code, 1, "stderr: {}", run.stderr);
    let json = run.json();
    assert_eq!(json["summary"]["failure_count"], 2);
    assert_eq!(
        json["summary"]["http_error_count"], 2,
        "both were HTTP failures"
    );
    assert_eq!(json["summary"]["sample_count"], 0);
    assert_eq!(json["requests_detail"][0]["error"]["code"], "MODEL_HTTP");
    assert_eq!(
        json["p5_cpu_ok"], false,
        "a channel with no samples cannot pass P5"
    );
}

#[test]
fn a_deadline_is_reported_as_a_model_timeout() {
    // The stub takes 700 ms; the probe is told to allow 150 ms.
    let stub = StubServer::start_with(Reply::Slow(700));
    let args = vec![
        String::from("run"),
        String::from("--base-url"),
        String::from(stub.base_url()),
        String::from("--model"),
        String::from(MODEL_ID),
        String::from("--requests"),
        String::from("1"),
        String::from("--timeout-ms"),
        String::from("150"),
        String::from("--json"),
    ];
    let run = probe(&as_args(&args));
    assert_eq!(run.code, 1, "stderr: {}", run.stderr);
    let json = run.json();
    assert_eq!(json["timeout_ms"], 150);
    assert_eq!(
        json["requests_detail"][0]["error"]["code"], "MODEL_TIMEOUT",
        "the deadline must be diagnosed: {}",
        json["requests_detail"][0]
    );
    // A timed-out call has no measurement to report, so it claims no usage and no
    // finish reason — only the diagnosis.
    assert!(json["requests_detail"][0]["usage"].is_null());
    assert!(json["requests_detail"][0]["finish_reason"].is_null());
}
