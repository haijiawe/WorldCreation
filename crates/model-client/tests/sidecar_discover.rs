//! `SidecarConfig::discover` tiering: explicit arguments → environment → data dir.
//!
//! Discovery reads the *process* environment, and an integration test cannot
//! change its own environment safely (`std::env::set_var` is `unsafe` in edition
//! 2024, and this workspace has no `unsafe`). Rather than weakening the tests
//! with "skip if the developer has the variables set", each test below re-runs
//! this very test binary as a child process with a deliberately chosen
//! environment: variables removed for the data-dir tiers, variables pointed at
//! fixture files for the precedence tiers. The assertions themselves live in the
//! child, so the developer's own shell cannot make them pass or vanish.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use model_client::sidecar::{ENV_MODEL_PATH, ENV_SERVER_PATH, SidecarConfig, server_binary_name};

/// Set in the child process, which then runs the assertions instead of re-spawning.
const CHILD_FLAG: &str = "WC_SIDECAR_DISCOVER_CHILD";

/// The fixture tree the parent built; the child recomputes the same paths from it.
const SCRATCH_DIR: &str = "WC_SIDECAR_DISCOVER_SCRATCH";

/// A unique directory under the system temp dir, removed when the test ends.
struct Scratch {
    path: PathBuf,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl Scratch {
    fn new(label: &str) -> Self {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "wc-model-client-discover-{}-{label}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("create the scratch directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Every fixture path discovery is asked about, built once by the parent and
/// recomputed identically by the child.
struct Fixture {
    /// A data dir with nothing in it: no models directory at all.
    empty: PathBuf,
    /// The documented layout: `models/llama-server/<binary>` plus one `.gguf`.
    data: PathBuf,
    /// The documented layout, but with *two* candidate `.gguf` files.
    ambiguous: PathBuf,
    /// A pair supplied as explicit arguments.
    explicit_server: PathBuf,
    explicit_model: PathBuf,
    /// A different pair, pointed at by the environment variables.
    env_server: PathBuf,
    env_model: PathBuf,
}

impl Fixture {
    fn build(scratch: &Path) -> Self {
        let fixture = Self {
            empty: scratch.join("empty-data-dir"),
            data: scratch.join("data-dir"),
            ambiguous: scratch.join("ambiguous-data-dir"),
            explicit_server: scratch.join("explicit").join(server_binary_name()),
            explicit_model: scratch.join("explicit").join("explicit model.gguf"),
            env_server: scratch.join("env").join(server_binary_name()),
            env_model: scratch.join("env").join("env model.gguf"),
        };
        // An empty data dir exists but contains no models.
        std::fs::create_dir_all(&fixture.empty).expect("create the empty data dir");
        // The documented layout, with a model file name containing a space.
        fixture.write(&fixture.data_server(), b"");
        fixture.write(&fixture.data_model(), b"gguf");
        // The same layout with two candidate models, which must be refused.
        fixture.write(&fixture.ambiguous_server(), b"");
        fixture.write(
            &fixture.ambiguous.join("models").join("first.gguf"),
            b"gguf",
        );
        fixture.write(
            &fixture.ambiguous.join("models").join("second.gguf"),
            b"gguf",
        );
        // The explicit and environment pairs.
        fixture.write(&fixture.explicit_server, b"");
        fixture.write(&fixture.explicit_model, b"gguf");
        fixture.write(&fixture.env_server, b"");
        fixture.write(&fixture.env_model, b"gguf");
        fixture
    }

    /// Writes `contents` to `path`, creating every parent directory.
    fn write(&self, path: &Path, contents: &[u8]) {
        let parent = path
            .parent()
            .expect("every fixture file has a parent directory");
        std::fs::create_dir_all(parent).expect("create the fixture directory");
        std::fs::write(path, contents).expect("write the fixture file");
    }

    fn data_server(&self) -> PathBuf {
        self.data
            .join("models")
            .join("llama-server")
            .join(server_binary_name())
    }

    fn data_model(&self) -> PathBuf {
        self.data.join("models").join("tiny model.gguf")
    }

    fn ambiguous_server(&self) -> PathBuf {
        self.ambiguous
            .join("models")
            .join("llama-server")
            .join(server_binary_name())
    }
}

/// Whether this process is the child that must run the assertions.
fn in_child() -> bool {
    std::env::var_os(CHILD_FLAG).is_some()
}

/// The fixture tree the parent handed to this child process.
fn fixture_from_env() -> Fixture {
    let scratch = std::env::var_os(SCRATCH_DIR).expect("the child is given a scratch directory");
    Fixture::build(Path::new(&scratch))
}

/// Re-runs this test binary for exactly `test_name`, with a controlled environment.
///
/// The child's exit status alone is not enough: a mistyped name makes the harness
/// run zero tests and still exit successfully, so the "1 passed" line is checked
/// too. A gate that can pass without running anything is not a gate.
fn run_child(test_name: &str, scratch: &Path, configure: impl FnOnce(&mut Command)) -> Output {
    let mut command = Command::new(std::env::current_exe().expect("this test executable path"));
    command
        .arg("--exact")
        .arg(test_name)
        .env(CHILD_FLAG, "1")
        .env(SCRATCH_DIR, scratch);
    configure(&mut command);
    let output = command
        .output()
        .expect("run this test binary as a child process");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "the child assertions failed for {test_name}:\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}"
    );
    assert!(
        stdout.contains("1 passed"),
        "the child must actually run one test, not silently match nothing:\n{stdout}"
    );
    output
}

#[test]
fn discover_without_environment_variables() {
    if in_child() {
        let fixture = fixture_from_env();

        let found = SidecarConfig::discover(None, None, &fixture.empty);
        assert!(
            found.is_none(),
            "an empty data dir with no explicit paths and no env vars must degrade, not error; found {found:?}"
        );

        let found = SidecarConfig::discover(None, None, &fixture.data)
            .expect("the documented data-dir layout must be found");
        assert_eq!(found.server_path, fixture.data_server());
        assert_eq!(found.model_path, fixture.data_model());

        let found = SidecarConfig::discover(
            Some(fixture.explicit_server.clone()),
            Some(fixture.explicit_model.clone()),
            &fixture.data,
        )
        .expect("both explicit paths exist");
        assert_eq!(
            found.server_path, fixture.explicit_server,
            "explicit must beat the data dir"
        );
        assert_eq!(found.model_path, fixture.explicit_model);

        let found =
            SidecarConfig::discover(Some(fixture.explicit_server.clone()), None, &fixture.data)
                .expect("a half-given explicit tier is skipped, so the data dir still applies");
        assert_eq!(
            found.server_path,
            fixture.data_server(),
            "an incomplete explicit pair must not be mixed with the data dir"
        );
        assert_eq!(found.model_path, fixture.data_model());

        let found = SidecarConfig::discover(None, None, &fixture.ambiguous);
        assert!(
            found.is_none(),
            "two candidate .gguf files are ambiguous and must not be guessed; found {found:?}"
        );
        return;
    }

    let scratch = Scratch::new("no-env");
    let fixture = Fixture::build(scratch.path());
    run_child(
        "discover_without_environment_variables",
        scratch.path(),
        |command| {
            command
                .env_remove(ENV_SERVER_PATH)
                .env_remove(ENV_MODEL_PATH);
        },
    );
    // The parent also proves the fixture is what the child described.
    assert!(fixture.data_server().is_file());
    assert!(fixture.ambiguous_server().is_file());
}

#[test]
fn discover_prefers_environment_variables_over_the_data_dir() {
    if in_child() {
        let fixture = fixture_from_env();

        let found = SidecarConfig::discover(None, None, &fixture.data)
            .expect("the env vars name existing files");
        assert_eq!(
            found.server_path, fixture.env_server,
            "env vars must beat the data dir"
        );
        assert_eq!(found.model_path, fixture.env_model);

        let found = SidecarConfig::discover(
            Some(fixture.explicit_server.clone()),
            Some(fixture.explicit_model.clone()),
            &fixture.data,
        )
        .expect("both explicit paths exist");
        assert_eq!(
            found.server_path, fixture.explicit_server,
            "explicit args must beat env vars"
        );
        assert_eq!(found.model_path, fixture.explicit_model);
        return;
    }

    let scratch = Scratch::new("env");
    let fixture = Fixture::build(scratch.path());
    run_child(
        "discover_prefers_environment_variables_over_the_data_dir",
        scratch.path(),
        |command| {
            command
                .env(ENV_SERVER_PATH, &fixture.env_server)
                .env(ENV_MODEL_PATH, &fixture.env_model);
        },
    );
}
