//! `SidecarConfig::discover` 的分级顺序：显式参数 → 环境变量 → 数据目录。
//!
//! 发现逻辑读取的是*进程*环境，而集成测试无法安全地修改自身环境
//! （在 edition 2024 中 `std::env::set_var` 是 `unsafe`，而本工作区不含
//! `unsafe`）。与其用“若开发者已设置这些变量就跳过”来削弱测试，下面每个
//! 测试都会把当前这个测试二进制重新作为子进程运行，并刻意指定一组环境：
//! 数据目录各层级移除相关变量，优先级各层级则把变量指向
//! fixture 文件。断言本身运行在子进程中，因此开发者自己的 shell
//! 既不能使它们通过，也不能使它们消失。
//!

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use model_client::sidecar::{ENV_MODEL_PATH, ENV_SERVER_PATH, SidecarConfig, server_binary_name};

/// 在子进程中设置；子进程据此直接执行断言，而不再重新 spawn。
const CHILD_FLAG: &str = "WC_SIDECAR_DISCOVER_CHILD";

/// 由父进程构建的 fixture 目录树；子进程据此重算出相同的路径。
const SCRATCH_DIR: &str = "WC_SIDECAR_DISCOVER_SCRATCH";

/// 系统临时目录下的唯一目录，测试结束时删除。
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

/// 发现逻辑所查询的每一条 fixture 路径，由父进程构建一次、
/// 再由子进程以完全相同的方式重算。
struct Fixture {
    /// 一个空的数据目录：根本没有 models 目录。
    empty: PathBuf,
    /// 文档规定的布局：`models/llama-server/<binary>` 外加一个 `.gguf`。
    data: PathBuf,
    /// 文档规定的布局，但存在*两个*候选 `.gguf` 文件。
    ambiguous: PathBuf,
    /// 作为显式参数提供的一对路径。
    explicit_server: PathBuf,
    explicit_model: PathBuf,
    /// 另一对路径，由环境变量指向。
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
        // 空数据目录虽存在，但不含任何模型。
        std::fs::create_dir_all(&fixture.empty).expect("create the empty data dir");
        // 文档规定的布局，其中模型文件名含有一个空格。
        fixture.write(&fixture.data_server(), b"");
        fixture.write(&fixture.data_model(), b"gguf");
        // 同样的布局，但有两个候选模型，必须被拒绝。
        fixture.write(&fixture.ambiguous_server(), b"");
        fixture.write(
            &fixture.ambiguous.join("models").join("first.gguf"),
            b"gguf",
        );
        fixture.write(
            &fixture.ambiguous.join("models").join("second.gguf"),
            b"gguf",
        );
        // 显式参数与环境变量各自提供的一对路径。
        fixture.write(&fixture.explicit_server, b"");
        fixture.write(&fixture.explicit_model, b"gguf");
        fixture.write(&fixture.env_server, b"");
        fixture.write(&fixture.env_model, b"gguf");
        fixture
    }

    /// 将 `contents` 写入 `path`，并逐级创建所有父目录。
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

/// 当前进程是否是需要执行断言的子进程。
fn in_child() -> bool {
    std::env::var_os(CHILD_FLAG).is_some()
}

/// 父进程交给此子进程的 fixture 目录树。
fn fixture_from_env() -> Fixture {
    let scratch = std::env::var_os(SCRATCH_DIR).expect("the child is given a scratch directory");
    Fixture::build(Path::new(&scratch))
}

/// 为恰好名为 `test_name` 的测试重新运行本测试二进制，并受控其环境。
///
/// 仅凭子进程的退出状态还不够：拼错的名字会让 harness
/// 一个测试都不运行却仍然成功退出，因此还要检查 "1 passed"
/// 这一行。一个不运行任何东西也能通过的闸门算不上闸门。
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
    // 父进程同时证明 fixture 正是子进程所描述的那一份。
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
