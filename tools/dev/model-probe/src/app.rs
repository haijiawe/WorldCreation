//! Wiring: arguments in, one measurement out.
//!
//! This module is the only place that knows the order of operations:
//!
//! 1. parse the command line (help is a result, not a diagnostic — it goes to
//!    stdout, while every *error* goes to stderr);
//! 2. derive the [`RunSpec`] from the options, stripping userinfo out of the URL
//!    on the way in so the report never has a chance to hold it;
//! 3. open exactly one [`ModelPort`] through [`Ports`] — the single seam where a
//!    test can substitute a scripted model;
//! 4. build the probe's minimal async runtime and ask the endpoint's health once
//!    (a warning on stderr, never a veto: a compatible endpoint is allowed to
//!    have no `/health`, and a run that fails is more informative than a run that
//!    refuses to happen);
//! 5. measure, fold the samples into a [`Report`], scrub both renderings, write
//!    the `--out` artifacts, print the chosen rendering, and return the code the
//!    report earned.
//!
//! The API key is read once, from [`API_KEY_ENV`], into [`Environment`]. It is
//! used to redact output and (for the hosted provider) by the adapter that reads
//! the same variable; it is never printed, and only `api_key_present` reaches the
//! report.

use std::io::Write;
use std::path::Path;

use crate::cli::{self, Command, RunOptions};
use crate::error::{Exit, ToolError};
use crate::provider::{API_KEY_ENV, LivePorts, Ports};
use crate::redact::{Redactor, strip_userinfo};
use crate::report::{HealthView, Report, RunSpec};
use crate::runner;

/// The report file written into `--out`.
const REPORT_JSON_FILE: &str = "report.json";

/// The human-readable report file written into `--out`.
const REPORT_TEXT_FILE: &str = "report.txt";

/// What the process could learn about its environment.
///
/// Today that is the one thing a run cannot be told on the command line: the API
/// key. Holding it in a value (instead of reading `std::env` deep inside the run)
/// is what lets the tests prove the key never reaches an artifact.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    /// The key, if the environment had a non-blank one.
    api_key: Option<String>,
}

impl Environment {
    /// Reads the process environment.
    pub fn from_process() -> Self {
        Self::new(std::env::var(API_KEY_ENV).ok())
    }

    /// Builds an environment from an explicit key; a blank key counts as absent.
    pub fn new(api_key: Option<String>) -> Self {
        Self {
            api_key: api_key.filter(|key| !key.trim().is_empty()),
        }
    }

    /// The key, or `None` when the environment has none.
    pub(crate) fn api_key(&self) -> Option<&str> {
        self.api_key.as_deref()
    }
}

/// Runs `model-probe` with the process's real ports, stdout and stderr.
///
/// Returns the process exit code: `0` measured and clean, `1` measured with at
/// least one failed request, `2` nothing measured.
pub fn run(argv: &[String], environment: &Environment) -> u8 {
    let ports = LivePorts::new(environment.api_key().map(str::to_string));
    let mut stdout = std::io::stdout();
    let mut stderr = std::io::stderr();
    run_with(argv, environment, &ports, &mut stdout, &mut stderr)
}

/// [`run`] with the port factory and the two streams injected.
///
/// Used by the tests, which need a scripted port and a captured transcript; the
/// real entry point passes [`LivePorts`] and the process's own streams.
pub(crate) fn run_with(
    argv: &[String],
    environment: &Environment,
    ports: &dyn Ports,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    // The redactor exists before anything can fail: every diagnostic below is
    // scrubbed before it reaches stderr, and a usage error may well quote the
    // `--base-url` it could not use.
    let redactor = Redactor::new(environment.api_key());

    let options = match cli::parse(argv) {
        Ok(Command::Help) => {
            // An explicit request for help is a result: it belongs on stdout so it
            // can be piped, and it is not a failure.
            let _ = writeln!(out, "{}", cli::USAGE_TEXT);
            return Exit::Success.code();
        }
        Ok(Command::Run(options)) => *options,
        Err(error) => return fail(err, &error, &redactor),
    };

    let spec = build_spec(&options, &redactor);

    let port = match ports.open(spec.provider, &spec.base_url, &spec.model, spec.timeout_ms) {
        Ok(port) => port,
        Err(error) => return fail(err, &error, &redactor),
    };

    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            return fail(
                err,
                &ToolError::environment(format!(
                    "could not start the probe's async runtime: {error}"
                )),
                &redactor,
            );
        }
    };

    let health = health_view(&runtime.block_on(port.health()), &redactor);
    if !health.ready {
        // Not fatal on purpose: a compatible endpoint may not implement /health,
        // and the measurement itself will say whether the channel works.
        let _ = writeln!(
            err,
            "model-probe: warning: the endpoint did not report itself ready ({}); measuring anyway",
            health.detail
        );
    }

    let records = runner::measure(&port, &spec, &runtime, &redactor);
    let report = Report::new(spec, Some(health), records);

    // Scrub both renderings once more: details captured from the adapter may quote
    // a URL, and the endpoint's own health text is not ours to trust.
    let text = redactor.redact(&report.to_text());
    let json = redactor.redact(&report.to_json().to_string());

    if let Some(directory) = &options.out {
        if let Err(error) = write_artifacts(directory, &text, &json) {
            return fail(err, &error, &redactor);
        }
        let _ = writeln!(
            err,
            "model-probe: wrote {} and {}",
            directory.join(REPORT_JSON_FILE).display(),
            directory.join(REPORT_TEXT_FILE).display()
        );
    }

    if options.json {
        let _ = writeln!(out, "{json}");
    } else {
        let _ = write!(out, "{text}");
    }

    report.exit().code()
}

/// The spec a run measures against, with the URL already defused.
fn build_spec(options: &RunOptions, redactor: &Redactor) -> RunSpec {
    RunSpec {
        provider: options.provider,
        // Kept for opening the port: this form is never rendered.
        base_url: options.base_url.clone(),
        // The only form that may reach a result field.
        display_base_url: strip_userinfo(&options.base_url),
        model: options.model.clone(),
        requests: options.requests,
        concurrency: options.concurrency,
        timeout_ms: options.timeout_ms,
        // The probe deliberately does not discard a warm-up call: the first
        // proposal of a run is a cost the world pays too.
        warmup_requests: 0,
        api_key_present: redactor.has_secret(),
    }
}

/// Captures the health answer, scrubbing whatever the endpoint chose to say.
fn health_view(health: &model_client::ModelHealth, redactor: &Redactor) -> HealthView {
    HealthView {
        ready: health.ready,
        detail: redactor.redact(&health.detail),
        model_id: health.model_id.clone(),
        context_tokens: health.context_tokens,
    }
}

/// Writes both renderings into `directory`, creating it if needed.
fn write_artifacts(directory: &Path, text: &str, json: &str) -> Result<(), ToolError> {
    std::fs::create_dir_all(directory).map_err(|error| {
        ToolError::environment(format!(
            "could not create the --out directory {}: {error}",
            directory.display()
        ))
    })?;
    for (name, body) in [(REPORT_JSON_FILE, json), (REPORT_TEXT_FILE, text)] {
        let path = directory.join(name);
        let contents = if body.ends_with('\n') {
            body.to_string()
        } else {
            format!("{body}\n")
        };
        std::fs::write(&path, contents).map_err(|error| {
            ToolError::environment(format!("could not write {}: {error}", path.display()))
        })?;
    }
    Ok(())
}

/// Reports a [`ToolError`] on stderr and returns its exit code.
///
/// The message is scrubbed first. A usage error routinely quotes the endpoint it
/// refused (`--base-url is unusable: bad base url ftp://user:pass@host: ...`), and
/// a diagnostic is still an output: userinfo never belongs in one.
fn fail(err: &mut dyn Write, error: &ToolError, redactor: &Redactor) -> u8 {
    // Diagnostics never go to stdout: stdout is the result stream.
    let _ = writeln!(err, "model-probe: {}", redactor.redact(error.message()));
    error.exit().code()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use model_client::mock::MockModelPort;
    use model_client::{ModelError, ModelPort};

    use super::*;
    use crate::provider::Provider;

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A scripted port factory: the test decides what the "model" answers.
    enum Script {
        /// Every call succeeds with the next text (repeating the last one).
        Texts(Vec<String>),
        /// Every call fails with these errors.
        Failures(Vec<ModelError>),
    }

    struct FakePorts(Script);

    impl Ports for FakePorts {
        fn open(
            &self,
            _provider: Provider,
            _base_url: &str,
            _model: &str,
            _timeout_ms: u64,
        ) -> Result<Arc<dyn ModelPort>, ToolError> {
            let port: Arc<dyn ModelPort> = match &self.0 {
                Script::Texts(texts) => Arc::new(MockModelPort::from_texts(texts.clone())),
                Script::Failures(errors) => {
                    // Build the scripted failures for as many calls as needed.
                    let mut script = Vec::new();
                    for _ in 0..64 {
                        let error = errors[0].clone();
                        script.push(Err(error));
                    }
                    Arc::new(MockModelPort::new(script))
                }
            };
            Ok(port)
        }
    }

    fn argv(raw: &[&str]) -> Vec<String> {
        raw.iter().map(|item| (*item).to_string()).collect()
    }

    struct Transcript {
        code: u8,
        stdout: String,
        stderr: String,
    }

    impl Transcript {
        fn json(&self) -> serde_json::Value {
            serde_json::from_str(self.stdout.trim()).unwrap_or_else(|error| {
                panic!("stdout is not one JSON object ({error}): {}", self.stdout)
            })
        }
    }

    /// Runs the tool in-process and captures both streams.
    fn run_with_ports(script: Script, environment: Environment, raw: &[&str]) -> Transcript {
        let ports = FakePorts(script);
        let mut out: Vec<u8> = Vec::new();
        let mut err: Vec<u8> = Vec::new();
        let code = run_with(&argv(raw), &environment, &ports, &mut out, &mut err);
        Transcript {
            code,
            stdout: String::from_utf8_lossy(&out).into_owned(),
            stderr: String::from_utf8_lossy(&err).into_owned(),
        }
    }

    /// A directory under the platform temp dir, removed on drop.
    struct Sandbox {
        root: PathBuf,
    }

    impl Sandbox {
        fn new() -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0);
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "model-probe-test-{}-{nanos}-{unique}",
                std::process::id()
            ));
            std::fs::create_dir_all(&root).expect("the test sandbox should be creatable");
            Self { root }
        }

        fn out_dir(&self) -> PathBuf {
            self.root.join("out")
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// The documented running shape: a local endpoint, three proposals.
    fn run_args() -> Vec<&'static str> {
        vec![
            "run",
            "--base-url",
            "http://127.0.0.1:18080",
            "--model",
            "llama-3.2-1b-instruct-q8_0",
            "--requests",
            "3",
        ]
    }

    fn ok_texts(count: usize) -> Script {
        Script::Texts(vec![String::from("{\"intent\":\"forage\"}"); count])
    }

    #[test]
    fn an_explicit_help_request_prints_usage_on_stdout_and_succeeds() {
        let transcript = run_with_ports(ok_texts(1), Environment::default(), &["--help"]);
        assert_eq!(transcript.code, 0);
        assert!(
            transcript.stdout.contains("Usage"),
            "help belongs on stdout: {}",
            transcript.stdout
        );
        assert!(transcript.stderr.is_empty(), "help is not a diagnostic");
    }

    #[test]
    fn a_usage_error_prints_on_stderr_and_exits_two_with_a_quiet_stdout() {
        // --requests 0 is a usage error: the contract asks for exit 2.
        let transcript = run_with_ports(
            ok_texts(1),
            Environment::default(),
            &[
                "run",
                "--base-url",
                "http://127.0.0.1:18080",
                "--model",
                "m",
                "--requests",
                "0",
            ],
        );
        assert_eq!(transcript.code, 2);
        assert!(
            transcript.stdout.is_empty(),
            "stdout must stay clean: {}",
            transcript.stdout
        );
        assert!(
            transcript.stderr.contains("model-probe: "),
            "{}",
            transcript.stderr
        );
        assert!(
            transcript.stderr.contains("--requests"),
            "{}",
            transcript.stderr
        );
    }

    #[test]
    fn a_measured_run_prints_a_report_and_exits_zero() {
        let transcript = run_with_ports(ok_texts(3), Environment::default(), &run_args());
        assert_eq!(transcript.code, 0, "stderr: {}", transcript.stderr);
        assert!(transcript.stdout.contains("model-probe report"));
        assert!(
            transcript.stdout.contains("samples=3"),
            "{}",
            transcript.stdout
        );
        assert!(
            transcript.stdout.contains("p5_verdict:"),
            "{}",
            transcript.stdout
        );
        assert!(
            transcript.stdout.contains("usage_prompt=0"),
            "the mock reports zero usage"
        );
        // The scripted port reports itself ready, so no warning is due.
        assert!(
            transcript.stdout.contains("health: ready=true"),
            "{}",
            transcript.stdout
        );
        assert!(
            !transcript.stderr.contains("warning"),
            "a ready endpoint must not warn: {}",
            transcript.stderr
        );
    }

    #[test]
    fn json_mode_prints_exactly_one_parseable_line() {
        let mut raw = run_args();
        raw.push("--json");
        let transcript = run_with_ports(ok_texts(3), Environment::default(), &raw);
        assert_eq!(transcript.code, 0, "stderr: {}", transcript.stderr);
        assert_eq!(
            transcript.stdout.lines().count(),
            1,
            "one line of JSON: {}",
            transcript.stdout
        );
        let json = transcript.json();
        assert_eq!(json["tool"], "model-probe");
        assert_eq!(json["schema_version"], 1);
        assert_eq!(json["provider"], "llama");
        assert_eq!(json["summary"]["sample_count"], 3);
    }

    #[test]
    fn a_failed_request_still_produces_a_report_and_exits_one() {
        let transcript = run_with_ports(
            Script::Failures(vec![ModelError::Unavailable {
                detail: String::from("connection refused"),
            }]),
            Environment::default(),
            &run_args(),
        );
        assert_eq!(transcript.code, 1, "stderr: {}", transcript.stderr);
        assert!(
            transcript.stdout.contains("failures=3"),
            "a sick channel is still a measurement: {}",
            transcript.stdout
        );
        assert!(
            transcript.stdout.contains("error_code=MODEL_UNAVAILABLE"),
            "{}",
            transcript.stdout
        );
    }

    #[test]
    fn empty_completions_are_counted_and_the_verdict_says_so() {
        // Three empty replies for three requests: a scripted port runs out of
        // script, and an exhausted script is a *failure*, not an empty completion.
        let transcript = run_with_ports(
            Script::Texts(vec![String::new(), String::new(), String::new()]),
            Environment::default(),
            &run_args(),
        );
        assert_eq!(
            transcript.code, 0,
            "an empty reply is not a transport failure"
        );
        assert!(
            transcript.stdout.contains("empty_completions=3"),
            "{}",
            transcript.stdout
        );
        assert!(
            transcript.stdout.contains("空完成"),
            "the verdict must name the silent failure: {}",
            transcript.stdout
        );
    }

    #[test]
    fn the_artifacts_carry_no_userinfo_and_no_key() {
        let sandbox = Sandbox::new();
        let out_dir = sandbox.out_dir();
        let out = out_dir.to_string_lossy().into_owned();
        let environment = Environment::new(Some(String::from("probe-super-secret")));
        let transcript = run_with_ports(
            ok_texts(3),
            environment,
            &[
                "run",
                // Credentials in the URL are legal input; they must not survive.
                "--base-url",
                "http://alice:hunter2@127.0.0.1:18080",
                "--model",
                "m",
                "--requests",
                "3",
                "--json",
                "--out",
                &out,
            ],
        );
        assert_eq!(transcript.code, 0, "stderr: {}", transcript.stderr);

        let json_text = std::fs::read_to_string(out_dir.join(REPORT_JSON_FILE))
            .expect("report.json should exist");
        let text = std::fs::read_to_string(out_dir.join(REPORT_TEXT_FILE))
            .expect("report.txt should exist");
        let everything = format!(
            "{}{}{}{}",
            transcript.stdout, transcript.stderr, json_text, text
        );
        for leaked in ["alice", "hunter2", "probe-super-secret"] {
            assert!(
                !everything.contains(leaked),
                "{leaked} leaked into an artifact: {everything}"
            );
        }
        let json: serde_json::Value = serde_json::from_str(&json_text).expect("valid json");
        assert_eq!(json["base_url"], "http://127.0.0.1:18080");
        assert_eq!(json["api_key_present"], true);
    }

    #[test]
    fn an_unwritable_out_directory_is_an_environment_error() {
        let sandbox = Sandbox::new();
        // A file where a directory is expected: create_dir_all must fail.
        let blocker = sandbox.root.join("blocker");
        std::fs::write(&blocker, "not a directory").expect("the blocker file should be writable");
        let out = blocker.to_string_lossy().into_owned();
        let transcript = run_with_ports(
            ok_texts(1),
            Environment::default(),
            &[
                "run",
                "--base-url",
                "http://127.0.0.1:18080",
                "--model",
                "m",
                "--requests",
                "1",
                "--out",
                &out,
            ],
        );
        assert_eq!(transcript.code, 2);
        assert!(transcript.stdout.is_empty(), "nothing was measured");
        assert!(transcript.stderr.contains("--out"), "{}", transcript.stderr);
    }

    #[test]
    fn the_hosted_provider_without_a_key_stops_before_measuring() {
        // The real port factory: the check happens before any request is made.
        let ports = LivePorts::new(None);
        let mut out: Vec<u8> = Vec::new();
        let mut err: Vec<u8> = Vec::new();
        let code = run_with(
            &argv(&[
                "run",
                "--base-url",
                "https://api.anthropic.com",
                "--model",
                "claude-sonnet-4-5",
                "--provider",
                "anthropic",
            ]),
            &Environment::default(),
            &ports,
            &mut out,
            &mut err,
        );

        assert_eq!(code, 2, "a missing key is an environment error, not a run");
        assert!(out.is_empty(), "nothing was measured");
        let stderr = String::from_utf8_lossy(&err);
        assert!(stderr.contains(API_KEY_ENV), "{stderr}");
    }

    #[test]
    fn a_usage_error_never_prints_the_userinfo_from_the_base_url() {
        // The unsupported-scheme message quotes the URL it refused; that URL may
        // carry credentials, so the diagnostic has to be scrubbed like any other
        // output. P1-6 was exactly this leak on the `fail()` path.
        let ports = LivePorts::new(None);
        let mut out: Vec<u8> = Vec::new();
        let mut err: Vec<u8> = Vec::new();
        let code = run_with(
            &argv(&[
                "run",
                "--base-url",
                "ftp://alice:hunter2@127.0.0.1:18080",
                "--model",
                "m",
                "--requests",
                "1",
            ]),
            &Environment::new(Some(String::from("probe-super-secret"))),
            &ports,
            &mut out,
            &mut err,
        );
        assert_eq!(code, 2);
        assert!(out.is_empty(), "nothing was measured");
        let stderr = String::from_utf8_lossy(&err);
        assert!(
            stderr.contains("127.0.0.1:18080"),
            "the host survives: {stderr}"
        );
        assert!(!stderr.contains("alice"), "userinfo leaked: {stderr}");
        assert!(!stderr.contains("hunter2"), "the password leaked: {stderr}");
        assert!(
            !stderr.contains("probe-super-secret"),
            "the key leaked: {stderr}"
        );
    }
}
