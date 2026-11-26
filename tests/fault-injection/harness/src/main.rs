//! `fault-harness` — the crash-injection harness for the WorldCreation save path.
//!
//! This binary exists to be **killed**. It is not a mock and it injects no `Result`: it opens a
//! real [`SqliteSaveSink`] on a real directory, runs a real [`WorldSession`] and saves in a loop,
//! printing one newline-terminated, flushed progress line per phase so a parent PowerShell script
//! knows exactly when to `Stop-Process -Force` it. A second invocation (`--verify`) opens the same
//! directory from scratch and asserts the save invariant.
//!
//! ```text
//! write mode:  fault-harness --world-dir <DIR> [--iterations N] [--payload-kib K]
//!                             [--orphan-window-ms MS] [--after-commit-ms MS] [--world-id HEX]
//! verify mode: fault-harness --verify --world-dir <DIR> [expectations...]
//! ```
//!
//! # Why there are deliberate sleeps here
//!
//! `thread::sleep` and `Instant::now` appear in this file on purpose. `tests/**` is outside the
//! determinism scan in `docs/dependency-rules.json` (that scan only walks `crates/world-*`), and
//! the sleeps are the only way to hold a live process inside a window that normally lasts
//! microseconds (`--orphan-window-ms`) or to make a run's timing observable. They never run in
//! shipped code: this binary is built only for the fault-injection suite. See the suite README.
//!
//! # The save protocol being tested
//!
//! `WorldSession::save` writes snapshot bytes first (`write_snapshot`) and commits the index
//! pointer second (`commit_pointer`, one SQLite transaction). A crash in between must leave the
//! previous generation authoritative; a crash after the commit must leave the new generation
//! readable *and* the previous one retained. `--verify` asserts exactly that, plus that the
//! payload bytes it reads back hash to the value the index recorded.

#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use world_domain::{Revision, Tick, WorldId};
use world_sim::{WorldSession, WorldState, default_registry, state_hash};
use world_store::saves::{SaveError, SaveMeta, SaveSink, SnapshotRef, SqliteSaveSink};

/// The invariant held and the command completed.
const EXIT_OK: u8 = 0;
/// A save invariant was violated, or the writer could not keep saving.
const EXIT_FAILURE: u8 = 1;
/// The command line was wrong.
const EXIT_USAGE: u8 = 2;

/// Default number of save iterations when `--iterations` is not given.
const DEFAULT_ITERATIONS: u32 = 8;
/// The world this harness writes. Fixed so `--verify` needs no extra input.
const DEFAULT_WORLD_ID: [u8; 16] = [0xfa; 16];
/// File name of the save index inside `--world-dir`.
const DB_FILE: &str = "world.db";
/// Snapshot root directory name inside `--world-dir`.
const SNAPSHOT_DIR: &str = "snapshots";
/// Prefix of the human-readable filler used to inflate the payload.
const FILLER_PREFIX: &str = "fault-injection/window";

const USAGE: &str = "\
usage:
  fault-harness --world-dir <DIR> [--iterations N] [--payload-kib K]
                [--orphan-window-ms MS] [--after-commit-ms MS] [--world-id HEX]
  fault-harness --verify --world-dir <DIR> [--world-id HEX]
                [--expect-latest GEN] [--expect-latest-hash HEX]
                [--expect-previous GEN] [--expect-previous-hash HEX]
                [--forbid-generation GEN] [--expect-orphan-hash HEX]
                [--expect-temp-file]

write mode prints `phase=` progress lines to stdout, one per line, flushed.
verify mode prints `check=` lines, then `verify=PASS` or `verify=FAIL`.
exit codes: 0 ok, 1 invariant failed, 2 usage";

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    if arguments
        .iter()
        .any(|argument| matches!(argument.as_str(), "--help" | "-h"))
    {
        println!("{USAGE}");
        return ExitCode::from(EXIT_OK);
    }
    let cli = match parse_cli(&arguments) {
        Ok(cli) => cli,
        Err(message) => {
            eprintln!("fault-harness: {message}");
            eprintln!("{USAGE}");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    if cli.verify {
        run_verify(&cli)
    } else {
        run_writer(&cli)
    }
}

// ---------------------------------------------------------------------------- output

/// Milliseconds since the process started, for the timing evidence the parent script reports.
fn elapsed_ms() -> u128 {
    static START: OnceLock<Instant> = OnceLock::new();
    let start = *START.get_or_init(Instant::now);
    start.elapsed().as_millis()
}

/// Writes one line and flushes it.
///
/// The flush is the whole point: a killed process loses buffered stdout, and the parent watches
/// these lines to decide when to kill. Write errors are ignored on purpose — a closed stdout pipe
/// must not turn into a save error in the code path under test.
fn emit(message: std::fmt::Arguments<'_>) {
    let stdout = io::stdout();
    let mut handle = stdout.lock();
    let _ = writeln!(handle, "t_ms={} {message}", elapsed_ms());
    let _ = handle.flush();
}

/// Lowercase hexadecimal, matching the form the store prints for payload hashes.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: [u8; 16] = *b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

// ---------------------------------------------------------------------------- command line

/// Everything the two modes need from the command line.
struct Cli {
    world_dir: PathBuf,
    verify: bool,
    iterations: u32,
    payload_kib: usize,
    orphan_window_ms: u64,
    after_commit_ms: u64,
    world_id: WorldId,
    expectations: Expectations,
}

/// What `--verify` must find. Every field is optional except `world_dir`; the parent script fills
/// in the values the writer printed before it was killed.
#[derive(Debug, Default, Clone)]
struct Expectations {
    latest: Option<u64>,
    latest_hash: Option<String>,
    previous: Option<u64>,
    previous_hash: Option<String>,
    forbidden_generation: Option<u64>,
    orphan_hash: Option<String>,
    temp_file: bool,
}

fn parse_cli(arguments: &[String]) -> Result<Cli, String> {
    let mut world_dir: Option<PathBuf> = None;
    let mut verify = false;
    let mut iterations = DEFAULT_ITERATIONS;
    let mut payload_kib = 0_usize;
    let mut orphan_window_ms = 0_u64;
    let mut after_commit_ms = 0_u64;
    let mut world_id = WorldId::from_bytes(DEFAULT_WORLD_ID);
    let mut expectations = Expectations::default();

    let mut index = 0;
    while index < arguments.len() {
        let flag = arguments[index].as_str();
        let takes_value = !matches!(flag, "--verify" | "--expect-temp-file");
        let value = if takes_value {
            let Some(candidate) = arguments.get(index + 1) else {
                return Err(format!("{flag} needs a value"));
            };
            index += 1;
            Some(candidate.as_str())
        } else {
            None
        };
        let text = value.unwrap_or_default();
        match flag {
            "--world-dir" => world_dir = Some(PathBuf::from(text)),
            "--iterations" => iterations = parse_number(text, flag)?,
            "--payload-kib" => payload_kib = parse_number(text, flag)?,
            "--orphan-window-ms" => orphan_window_ms = parse_number(text, flag)?,
            "--after-commit-ms" => after_commit_ms = parse_number(text, flag)?,
            "--world-id" => {
                world_id = WorldId::from_hex(text).map_err(|error| format!("{flag}: {error}"))?;
            }
            "--verify" => verify = true,
            "--expect-latest" => expectations.latest = Some(parse_number(text, flag)?),
            "--expect-latest-hash" => expectations.latest_hash = Some(text.to_owned()),
            "--expect-previous" => expectations.previous = Some(parse_number(text, flag)?),
            "--expect-previous-hash" => expectations.previous_hash = Some(text.to_owned()),
            "--forbid-generation" => {
                expectations.forbidden_generation = Some(parse_number(text, flag)?);
            }
            "--expect-orphan-hash" => expectations.orphan_hash = Some(text.to_owned()),
            "--expect-temp-file" => expectations.temp_file = true,
            other => return Err(format!("unknown argument: {other}")),
        }
        index += 1;
    }

    let world_dir = world_dir.ok_or_else(|| "--world-dir is required".to_owned())?;
    if iterations == 0 {
        return Err("--iterations must be at least 1".to_owned());
    }
    Ok(Cli {
        world_dir,
        verify,
        iterations,
        payload_kib,
        orphan_window_ms,
        after_commit_ms,
        world_id,
        expectations,
    })
}

fn parse_number<T>(text: &str, flag: &str) -> Result<T, String>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    text.parse::<T>()
        .map_err(|error| format!("{flag}: {error}"))
}

// ---------------------------------------------------------------------------- write mode

/// Builds the world the harness saves.
///
/// `WorldState::default()` plus a fixed seed and a deterministic filler name: the payload size is
/// what widens window 1 (a bigger payload means a longer write+fsync), and the name bytes are what
/// make a kill mid-write leave a visibly in-progress temporary file. The filler is inert data; the
/// six default systems do not read it.
fn build_world(world_id: WorldId, payload_kib: usize) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_id = world_id;
    state.meta.world_seed = 0x0000_0004_5eed_0001;
    let mut name = String::with_capacity(FILLER_PREFIX.len() + payload_kib * 1024);
    name.push_str(FILLER_PREFIX);
    for _ in 0..payload_kib * 1024 {
        name.push('W');
    }
    state.meta.name = name;
    state
}

fn run_writer(cli: &Cli) -> ExitCode {
    emit(format_args!(
        "harness=mode=write world_id={} pid={} world_dir={}",
        cli.world_id.to_hex(),
        std::process::id(),
        cli.world_dir.display()
    ));
    match write_loop(cli) {
        Ok(()) => {
            emit(format_args!(
                "harness=finished iterations={}",
                cli.iterations
            ));
            ExitCode::from(EXIT_OK)
        }
        Err(message) => {
            emit(format_args!("harness=error reason=\"{message}\""));
            ExitCode::from(EXIT_FAILURE)
        }
    }
}

fn write_loop(cli: &Cli) -> Result<(), String> {
    let db_path = cli.world_dir.join(DB_FILE);
    let snapshot_root = cli.world_dir.join(SNAPSHOT_DIR);
    if db_path.exists() {
        return Err(format!(
            "world directory already holds a save index ({}); use a fresh directory",
            db_path.display()
        ));
    }
    fs::create_dir_all(&cli.world_dir)
        .map_err(|error| format!("create {}: {error}", cli.world_dir.display()))?;
    let sink = SqliteSaveSink::open(&db_path, &snapshot_root)
        .map_err(|error| format!("open save index: {error}"))?;
    emit(format_args!(
        "harness=index db={} snapshot_root={}",
        db_path.display(),
        snapshot_root.display()
    ));

    let markers = MarkerSink {
        inner: sink,
        next_generation: 1,
        last_hash: None,
        orphan_window_ms: cli.orphan_window_ms,
    };
    let registry = default_registry().map_err(|error| format!("build registry: {error}"))?;
    let mut session = WorldSession::new(
        build_world(cli.world_id, cli.payload_kib),
        registry,
        markers,
    );
    session
        .start()
        .map_err(|error| format!("start session: {error}"))?;

    for iteration in 1..=cli.iterations {
        session
            .advance(1)
            .map_err(|error| format!("advance iteration {iteration}: {error}"))?;
        emit(format_args!(
            "phase=advance iteration={iteration} tick={} revision={}",
            session.tick(),
            session.world().meta.revision
        ));
        let meta = session
            .save()
            .map_err(|error| format!("save iteration {iteration}: {error}"))?;
        emit(format_args!(
            "phase=save-done generation={} tick={} revision={} hash={} state_hash={} payload_len={}",
            meta.generation,
            meta.tick,
            meta.revision,
            hex(&meta.snapshot.payload_hash),
            hex(&state_hash(session.world())),
            meta.snapshot.payload_len
        ));
        if cli.after_commit_ms > 0 {
            emit(format_args!(
                "phase=quiet-after-commit-ms={} generation={}",
                cli.after_commit_ms, meta.generation
            ));
            thread::sleep(Duration::from_millis(cli.after_commit_ms));
        }
    }
    Ok(())
}

/// A [`SaveSink`] decorator that narrates the two-step protocol to stdout.
///
/// It is a pass-through: every decision stays inside [`SqliteSaveSink`]. The only additions are
/// the flushed phase markers (so the parent can kill at a precise step) and one deliberate sleep
/// after the bytes are durable but before the session commits the pointer.
struct MarkerSink {
    inner: SqliteSaveSink,
    next_generation: u64,
    last_hash: Option<[u8; 32]>,
    orphan_window_ms: u64,
}

impl SaveSink for MarkerSink {
    fn write_snapshot(
        &mut self,
        world_id: WorldId,
        tick: Tick,
        revision: Revision,
        payload: &[u8],
    ) -> Result<SnapshotRef, SaveError> {
        let generation = self.next_generation;
        let digest = blake3::hash(payload);
        emit(format_args!(
            "phase=write-start generation={generation} tick={tick} revision={revision} payload_len={}",
            payload.len()
        ));
        let reference = self
            .inner
            .write_snapshot(world_id, tick, revision, payload)?;
        self.last_hash = Some(reference.payload_hash);
        emit(format_args!(
            "phase=write-done generation={generation} payload_len={} hash={} payload_hash_is_blake3={}",
            reference.payload_len,
            hex(&reference.payload_hash),
            reference.payload_hash == *digest.as_bytes()
        ));
        if self.orphan_window_ms > 0 {
            emit(format_args!(
                "phase=orphan-window-ms={} generation={generation}",
                self.orphan_window_ms
            ));
            thread::sleep(Duration::from_millis(self.orphan_window_ms));
        }
        Ok(reference)
    }

    fn commit_pointer(&mut self, meta: &SaveMeta) -> Result<(), SaveError> {
        let generation = meta.generation;
        emit(format_args!("phase=commit-start generation={generation}"));
        self.inner.commit_pointer(meta)?;
        let hash = match self.last_hash {
            Some(bytes) => hex(&bytes),
            None => "-".to_owned(),
        };
        emit(format_args!(
            "phase=commit-done generation={generation} hash={hash}"
        ));
        self.next_generation = generation.saturating_add(1);
        Ok(())
    }

    fn read_snapshot(&self, meta: &SaveMeta) -> Result<Vec<u8>, SaveError> {
        self.inner.read_snapshot(meta)
    }

    fn latest_save(&self, world_id: WorldId) -> Result<Option<SaveMeta>, SaveError> {
        self.inner.latest_save(world_id)
    }

    fn previous_save(&self, world_id: WorldId) -> Result<Option<SaveMeta>, SaveError> {
        self.inner.previous_save(world_id)
    }

    fn saves(&self, world_id: WorldId) -> Result<Vec<SaveMeta>, SaveError> {
        self.inner.saves(world_id)
    }
}

// ---------------------------------------------------------------------------- verify mode

/// One verification run's verdict: it collects failures instead of stopping at the first one, so
/// the parent script sees every invariant that broke.
#[derive(Default)]
struct Report {
    checks: usize,
    failures: Vec<String>,
}

impl Report {
    fn check(&mut self, name: &str, ok: bool, detail: impl Into<String>) {
        self.checks += 1;
        let detail = detail.into();
        if ok {
            emit(format_args!("check={name} result=PASS {detail}"));
        } else {
            emit(format_args!("check={name} result=FAIL {detail}"));
            self.failures.push(format!("{name}: {detail}"));
        }
    }

    fn finish(self) -> ExitCode {
        if self.failures.is_empty() {
            emit(format_args!("verify=PASS checks={}", self.checks));
            ExitCode::from(EXIT_OK)
        } else {
            for failure in &self.failures {
                emit(format_args!("failed_check={failure}"));
            }
            emit(format_args!(
                "verify=FAIL failures={} checks={}",
                self.failures.len(),
                self.checks
            ));
            ExitCode::from(EXIT_FAILURE)
        }
    }
}

fn run_verify(cli: &Cli) -> ExitCode {
    let db_path = cli.world_dir.join(DB_FILE);
    let snapshot_root = cli.world_dir.join(SNAPSHOT_DIR);
    emit(format_args!(
        "verify=mode=read world_dir={} world_id={} db={} snapshot_root={}",
        cli.world_dir.display(),
        cli.world_id.to_hex(),
        db_path.display(),
        snapshot_root.display()
    ));

    let mut report = Report::default();
    // Post-mortem disk state: temp files (bytes were in flight) and every snapshot file (some may
    // be unindexed orphans, which is exactly what window 2 leaves behind).
    let files = collect_files(&snapshot_root);
    let mut temp_files = Vec::new();
    let mut snapshots_on_disk = Vec::new();
    for path in &files {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') && name.contains(".tmp-") {
            temp_files.push(path.clone());
        } else if name.ends_with(".wcsnap") {
            snapshots_on_disk.push(path.clone());
        }
    }
    emit(format_args!(
        "disk snapshot_files={} temp_files={}",
        snapshots_on_disk.len(),
        temp_files.len()
    ));
    for path in &temp_files {
        let bytes = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        emit(format_args!(
            "disk temp_file={} bytes={bytes}",
            display_relative(path, &snapshot_root)
        ));
    }

    // Opening the index is what a fresh process must be able to do after the crash.
    let sink = match SqliteSaveSink::open(&db_path, &snapshot_root) {
        Ok(sink) => {
            report.check("index-open", true, db_path.display().to_string());
            sink
        }
        Err(error) => {
            report.check("index-open", false, error.to_string());
            return report.finish();
        }
    };

    let saves = match sink.saves(cli.world_id) {
        Ok(saves) => saves,
        Err(error) => {
            report.check("index-readable", false, error.to_string());
            return report.finish();
        }
    };
    let generations: Vec<String> = saves
        .iter()
        .map(|meta| meta.generation.to_string())
        .collect();
    emit(format_args!(
        "index saves={} generations=[{}]",
        saves.len(),
        generations.join(",")
    ));
    report.check(
        "index-nonempty",
        !saves.is_empty(),
        format!("saves={}", saves.len()),
    );
    if saves.is_empty() {
        report.check(
            "latest-present",
            false,
            "the index has no save for this world: the writer committed nothing",
        );
        return report.finish();
    }

    // ---- latest_save: present, expected generation, payload reads back with matching hash
    let latest = match sink.latest_save(cli.world_id) {
        Ok(Some(meta)) => meta,
        Ok(None) => {
            report.check("latest-present", false, "latest_save returned None");
            return report.finish();
        }
        Err(error) => {
            report.check("latest-present", false, error.to_string());
            return report.finish();
        }
    };
    emit(format_args!(
        "latest generation={} tick={} revision={} payload_len={} payload_hash={} snapshot={}",
        latest.generation,
        latest.tick,
        latest.revision,
        latest.snapshot.payload_len,
        hex(&latest.snapshot.payload_hash),
        latest.snapshot.path
    ));
    report.check(
        "latest-present",
        true,
        format!("generation={}", latest.generation),
    );
    if let Some(expected) = cli.expectations.latest {
        report.check(
            "latest-generation",
            latest.generation == expected,
            format!("expected={expected} actual={}", latest.generation),
        );
    }
    match sink.read_snapshot(&latest) {
        Ok(payload) => {
            let computed = blake3::hash(&payload);
            report.check(
                "latest-payload-hash",
                computed.as_bytes() == &latest.snapshot.payload_hash,
                format!(
                    "recorded={} recomputed={} bytes={}",
                    hex(&latest.snapshot.payload_hash),
                    hex(computed.as_bytes()),
                    payload.len()
                ),
            );
            report.check(
                "latest-payload-length",
                payload.len() as u64 == latest.snapshot.payload_len,
                format!(
                    "recorded={} read={}",
                    latest.snapshot.payload_len,
                    payload.len()
                ),
            );
            if let Some(expected) = &cli.expectations.latest_hash {
                report.check(
                    "latest-expected-hash",
                    hex(computed.as_bytes()) == *expected,
                    format!(
                        "expected={expected} recomputed={}",
                        hex(computed.as_bytes())
                    ),
                );
            }
        }
        Err(error) => {
            report.check("latest-read", false, error.to_string());
        }
    };
    if let Some(expected) = &cli.expectations.latest_hash {
        report.check(
            "latest-index-hash",
            hex(&latest.snapshot.payload_hash) == *expected,
            format!(
                "expected={expected} indexed={}",
                hex(&latest.snapshot.payload_hash)
            ),
        );
    }

    // ---- previous_save: the generation a crash must not have taken away
    let previous = match sink.previous_save(cli.world_id) {
        Ok(Some(meta)) => Some(meta),
        Ok(None) => {
            report.check(
                "previous-present",
                cli.expectations.previous.is_none(),
                "previous_save returned None".to_owned(),
            );
            None
        }
        Err(error) => {
            report.check("previous-present", false, error.to_string());
            None
        }
    };
    if let Some(previous) = &previous {
        emit(format_args!(
            "previous generation={} tick={} revision={} payload_len={} payload_hash={}",
            previous.generation,
            previous.tick,
            previous.revision,
            previous.snapshot.payload_len,
            hex(&previous.snapshot.payload_hash)
        ));
        report.check(
            "previous-present",
            true,
            format!("generation={}", previous.generation),
        );
        if let Some(expected) = cli.expectations.previous {
            report.check(
                "previous-generation",
                previous.generation == expected,
                format!("expected={expected} actual={}", previous.generation),
            );
        }
        match sink.read_snapshot(previous) {
            Ok(payload) => {
                let computed = blake3::hash(&payload);
                report.check(
                    "previous-payload-hash",
                    computed.as_bytes() == &previous.snapshot.payload_hash,
                    format!(
                        "recorded={} recomputed={} bytes={}",
                        hex(&previous.snapshot.payload_hash),
                        hex(computed.as_bytes()),
                        payload.len()
                    ),
                );
                if let Some(expected) = &cli.expectations.previous_hash {
                    report.check(
                        "previous-expected-hash",
                        hex(computed.as_bytes()) == *expected,
                        format!(
                            "expected={expected} recomputed={}",
                            hex(computed.as_bytes())
                        ),
                    );
                }
            }
            Err(error) => report.check("previous-read", false, error.to_string()),
        }
    }

    // ---- the in-flight generation must not have reached the index
    if let Some(forbidden) = cli.expectations.forbidden_generation {
        let present = saves.iter().any(|meta| meta.generation == forbidden);
        report.check(
            "forbidden-generation-absent",
            !present,
            format!("generation={forbidden} indexed={present}"),
        );
    }

    // ---- window 2 evidence: bytes durable on disk, never indexed
    if let Some(expected_hash) = &cli.expectations.orphan_hash {
        let expected_name = format!("{expected_hash}.wcsnap");
        let on_disk = snapshots_on_disk.iter().find(|path| {
            path.file_name().and_then(|name| name.to_str()) == Some(expected_name.as_str())
        });
        let indexed = saves
            .iter()
            .any(|meta| meta.snapshot.path.ends_with(&expected_name));
        report.check(
            "orphan-bytes-on-disk",
            on_disk.is_some(),
            format!("file={expected_name}"),
        );
        report.check(
            "orphan-not-indexed",
            !indexed,
            format!("file={expected_name} indexed={indexed}"),
        );
        if let Some(path) = on_disk {
            let bytes = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
            emit(format_args!(
                "disk orphan_file={} bytes={bytes}",
                display_relative(path, &snapshot_root)
            ));
        }
    }

    // ---- window 1 evidence: the writer died with bytes in flight, before the rename
    if cli.expectations.temp_file {
        report.check(
            "temp-file-leftover",
            !temp_files.is_empty(),
            format!("temp_files={}", temp_files.len()),
        );
    }

    // ---- a fresh session must decode the latest payload back to the same state hash
    let registry = match default_registry() {
        Ok(registry) => registry,
        Err(error) => {
            report.check("registry", false, error.to_string());
            return report.finish();
        }
    };
    let reload_sink = match SqliteSaveSink::open(&db_path, &snapshot_root) {
        Ok(sink) => sink,
        Err(error) => {
            report.check("index-reopen", false, error.to_string());
            return report.finish();
        }
    };
    match WorldSession::open(cli.world_id, registry, reload_sink) {
        Ok(mut session) => {
            let loaded_hash = hex(&state_hash(session.world()));
            emit(format_args!(
                "session loaded generation={} tick={} state_hash={}",
                session
                    .last_save()
                    .map(|meta| meta.generation)
                    .unwrap_or_default(),
                session.tick(),
                loaded_hash
            ));
            report.check("latest-decodes", true, format!("state_hash={loaded_hash}"));
            report.check(
                "latest-state-hash",
                loaded_hash == hex(&latest.snapshot.payload_hash),
                format!(
                    "indexed={} decoded={}",
                    hex(&latest.snapshot.payload_hash),
                    loaded_hash
                ),
            );
            if let Some(expected) = &cli.expectations.latest_hash {
                report.check(
                    "latest-decoded-hash",
                    loaded_hash == *expected,
                    format!("expected={expected} decoded={loaded_hash}"),
                );
            }
            // load_previous is the recovery path a user gets after a crash: it must adopt the
            // retained generation and it must be the generation the writer printed.
            match session.load_previous() {
                Ok(adopted) => {
                    let adopted_hash = hex(&state_hash(session.world()));
                    emit(format_args!(
                        "session previous-loaded generation={} tick={} state_hash={adopted_hash}",
                        adopted.generation,
                        session.tick()
                    ));
                    report.check(
                        "previous-loadable",
                        true,
                        format!("generation={}", adopted.generation),
                    );
                    if let Some(previous) = &previous {
                        report.check(
                            "previous-load-matches",
                            adopted.generation == previous.generation
                                && adopted_hash == hex(&previous.snapshot.payload_hash),
                            format!(
                                "expected_generation={} actual_generation={} expected_hash={} loaded_hash={}",
                                previous.generation,
                                adopted.generation,
                                hex(&previous.snapshot.payload_hash),
                                adopted_hash
                            ),
                        );
                    }
                }
                Err(error) => report.check("previous-loadable", false, error.to_string()),
            }
        }
        Err(error) => {
            report.check("latest-decodes", false, error.to_string());
        }
    }

    report.finish()
}

// ---------------------------------------------------------------------------- disk helpers

fn collect_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_files_into(root, &mut files);
    files.sort();
    files
}

fn collect_files_into(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => collect_files_into(&path, files),
            Ok(kind) if kind.is_file() => files.push(path),
            _ => {}
        }
    }
}

fn display_relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

// ---------------------------------------------------------------------------- unit tests

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn hex_is_lowercase_and_two_digits_per_byte() {
        assert_eq!(hex(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
        assert_eq!(hex(&[]), "");
    }

    #[test]
    fn parse_defaults() {
        let cli = parse_cli(&arguments(&["--world-dir", "scratch"])).expect("parse");
        assert!(!cli.verify);
        assert_eq!(cli.iterations, DEFAULT_ITERATIONS);
        assert_eq!(cli.payload_kib, 0);
        assert_eq!(cli.orphan_window_ms, 0);
        assert_eq!(cli.after_commit_ms, 0);
        assert_eq!(cli.world_id, WorldId::from_bytes(DEFAULT_WORLD_ID));
        assert_eq!(cli.world_dir, PathBuf::from("scratch"));
    }

    #[test]
    fn parse_verify_expectations() {
        let cli = parse_cli(&arguments(&[
            "--verify",
            "--world-dir",
            "scratch",
            "--expect-latest",
            "3",
            "--expect-latest-hash",
            "ab",
            "--expect-previous",
            "2",
            "--forbid-generation",
            "4",
            "--expect-orphan-hash",
            "cd",
            "--expect-temp-file",
        ]))
        .expect("parse");
        assert!(cli.verify);
        assert_eq!(cli.expectations.latest, Some(3));
        assert_eq!(cli.expectations.latest_hash.as_deref(), Some("ab"));
        assert_eq!(cli.expectations.previous, Some(2));
        assert_eq!(cli.expectations.forbidden_generation, Some(4));
        assert_eq!(cli.expectations.orphan_hash.as_deref(), Some("cd"));
        assert!(cli.expectations.temp_file);
    }

    #[test]
    fn parse_rejects_unknown_argument() {
        assert!(parse_cli(&arguments(&["--world-dir", "scratch", "--nope"])).is_err());
    }

    #[test]
    fn parse_requires_a_world_dir() {
        assert!(parse_cli(&arguments(&[])).is_err());
        assert!(parse_cli(&arguments(&["--iterations", "2"])).is_err());
    }

    #[test]
    fn parse_rejects_zero_iterations() {
        assert!(parse_cli(&arguments(&["--world-dir", "scratch", "--iterations", "0"])).is_err());
    }

    #[test]
    fn world_is_deterministic_and_payload_kib_changes_it() {
        let id = WorldId::from_bytes(DEFAULT_WORLD_ID);
        let first = build_world(id, 1);
        let second = build_world(id, 1);
        assert_eq!(state_hash(&first), state_hash(&second));
        assert_eq!(first.meta.world_id, id);
        assert!(first.meta.name.len() >= 1024);
        let different = build_world(id, 2);
        assert_ne!(state_hash(&first), state_hash(&different));
    }
}
