//! What a caller is allowed to ask the launcher to run, and the closed set of ways that ask is
//! refused.
//!
//! A [`ServerSpec`] is *data*: it names an executable, an explicit working directory, the exact
//! environment variables the child may inherit, the directories and host names the server
//! declares it needs, three timeouts and one frame cap. Nothing here touches a process or the
//! filesystem; [`ServerSpec::validate`] is a pure pass over the bytes and the shape of the value,
//! so a spec can be validated by a policy layer that is not allowed to do IO (which is exactly
//! what `agent-runtime` does with it).
//!
//! # The privilege model, stated honestly
//!
//! Three things are *enforced* by the launcher, because they are properties of how the child is
//! created: the working directory is the one in the spec (never the caller's), the environment is
//! `env_clear()` plus exactly the whitelisted names, and the executable must live inside a
//! declared directory. One thing is only *declared*: `allowed_directories` / `allowed_hosts` say
//! what the server needs, and `agent-runtime` refuses to register the server unless the
//! capability grant covers that declaration — but this crate does not sandbox the child, so a
//! hostile server can still open any path or socket its user account can. That gap is recorded in
//! `jobs/JOB-0022-mcp-client/verification.md` under "not verified" rather than papered over.

use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// The longest executable path accepted, in bytes.
pub const MAX_EXECUTABLE_BYTES: usize = 1024;
/// The most arguments a spec may carry.
pub const MAX_ARGUMENTS: usize = 32;
/// The longest single argument accepted, in bytes.
pub const MAX_ARGUMENT_BYTES: usize = 512;
/// The most environment variable names a whitelist may hold.
pub const MAX_ENVIRONMENT_NAMES: usize = 16;
/// The longest environment variable name accepted, in bytes.
pub const MAX_ENVIRONMENT_NAME_BYTES: usize = 64;
/// The most directories a spec may declare.
pub const MAX_ALLOWED_DIRECTORIES: usize = 8;
/// The most host names a spec may declare.
pub const MAX_ALLOWED_HOSTS: usize = 8;
/// The longest host name accepted, in bytes (DNS names are bounded at 253).
pub const MAX_HOST_BYTES: usize = 253;
/// The largest frame, in bytes, a spec may configure.
pub const MAX_FRAME_BYTES_LIMIT: usize = 16 * 1024 * 1024;
/// The smallest frame a spec may configure; below this even an `initialize` cannot fit.
pub const MIN_FRAME_BYTES_LIMIT: usize = 64;
/// The shortest timeout a spec may configure.
pub const MIN_TIMEOUT: Duration = Duration::from_millis(1);
/// The longest timeout a spec may configure.
pub const MAX_TIMEOUT: Duration = Duration::from_secs(600);

/// Default startup budget: how long `initialize` may take.
pub const DEFAULT_START_TIMEOUT: Duration = Duration::from_secs(10);
/// Default per-call budget.
pub const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// Default idle budget: how long the pipe may stay silent before it is torn down.
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// Default frame cap (one JSON-RPC message per line).
pub const DEFAULT_MAX_FRAME_BYTES: usize = 1024 * 1024;

/// The protocol revision this client speaks.
///
/// A single revision, negotiated strictly: the server's answer to `initialize` must equal this
/// string. There is no downgrade ladder, because a client that silently accepts an older
/// revision is claiming a compatibility it has not tested.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// A closed set of reasons a [`ServerSpec`] is refused.
///
/// Each variant names the *rule* that was broken, never the value that broke it: the value goes
/// into the HTTP-free detail string of `agent-runtime`'s refusal, where it is bounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SpecError {
    /// The executable path is empty.
    EmptyExecutable,
    /// A path (executable, working directory, allowed directory) is not absolute.
    PathNotAbsolute,
    /// A path is longer than its byte cap.
    PathTooLong,
    /// A path contains a NUL byte.
    PathContainsNul,
    /// The executable is not inside any declared allowed directory.
    ExecutableOutsideAllowedDirectories,
    /// The working directory is not inside any declared allowed directory.
    WorkingDirectoryOutsideAllowedDirectories,
    /// More arguments than [`MAX_ARGUMENTS`].
    TooManyArguments,
    /// An argument is longer than [`MAX_ARGUMENT_BYTES`].
    ArgumentTooLong,
    /// An argument contains a NUL byte.
    ArgumentContainsNul,
    /// More environment names than [`MAX_ENVIRONMENT_NAMES`].
    TooManyEnvironmentNames,
    /// An environment name is not a plain ASCII identifier no longer than its cap.
    InvalidEnvironmentName,
    /// More allowed directories than [`MAX_ALLOWED_DIRECTORIES`].
    TooManyAllowedDirectories,
    /// More allowed hosts than [`MAX_ALLOWED_HOSTS`].
    TooManyAllowedHosts,
    /// A host name is not a lower-case dotted DNS name.
    InvalidHost,
    /// A timeout is outside `[`[`MIN_TIMEOUT`]`, `[`[`MAX_TIMEOUT`]`]`.
    TimeoutOutOfRange,
    /// The frame cap is outside `[`[`MIN_FRAME_BYTES_LIMIT`]`, `[`[`MAX_FRAME_BYTES_LIMIT`]`]`.
    FrameLimitOutOfRange,
}

impl SpecError {
    /// Every code, in declaration order.
    pub const ALL: [Self; 16] = [
        Self::EmptyExecutable,
        Self::PathNotAbsolute,
        Self::PathTooLong,
        Self::PathContainsNul,
        Self::ExecutableOutsideAllowedDirectories,
        Self::WorkingDirectoryOutsideAllowedDirectories,
        Self::TooManyArguments,
        Self::ArgumentTooLong,
        Self::ArgumentContainsNul,
        Self::TooManyEnvironmentNames,
        Self::InvalidEnvironmentName,
        Self::TooManyAllowedDirectories,
        Self::TooManyAllowedHosts,
        Self::InvalidHost,
        Self::TimeoutOutOfRange,
        Self::FrameLimitOutOfRange,
    ];

    /// The stable lower-snake spelling used in logs and audit records.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyExecutable => "empty_executable",
            Self::PathNotAbsolute => "path_not_absolute",
            Self::PathTooLong => "path_too_long",
            Self::PathContainsNul => "path_contains_nul",
            Self::ExecutableOutsideAllowedDirectories => "executable_outside_allowed_directories",
            Self::WorkingDirectoryOutsideAllowedDirectories => {
                "working_directory_outside_allowed_directories"
            }
            Self::TooManyArguments => "too_many_arguments",
            Self::ArgumentTooLong => "argument_too_long",
            Self::ArgumentContainsNul => "argument_contains_nul",
            Self::TooManyEnvironmentNames => "too_many_environment_names",
            Self::InvalidEnvironmentName => "invalid_environment_name",
            Self::TooManyAllowedDirectories => "too_many_allowed_directories",
            Self::TooManyAllowedHosts => "too_many_allowed_hosts",
            Self::InvalidHost => "invalid_host",
            Self::TimeoutOutOfRange => "timeout_out_of_range",
            Self::FrameLimitOutOfRange => "frame_limit_out_of_range",
        }
    }

    /// A one-line explanation for a human, without the offending value.
    pub const fn describe(self) -> &'static str {
        match self {
            Self::EmptyExecutable => "the executable path is empty",
            Self::PathNotAbsolute => "every path in a spec must be absolute",
            Self::PathTooLong => "a path in the spec is longer than its byte cap",
            Self::PathContainsNul => "a path in the spec contains a NUL byte",
            Self::ExecutableOutsideAllowedDirectories => {
                "the executable is not inside one of the declared allowed directories"
            }
            Self::WorkingDirectoryOutsideAllowedDirectories => {
                "the working directory is not inside one of the declared allowed directories"
            }
            Self::TooManyArguments => "the spec carries more arguments than the cap allows",
            Self::ArgumentTooLong => "an argument is longer than its byte cap",
            Self::ArgumentContainsNul => "an argument contains a NUL byte",
            Self::TooManyEnvironmentNames => "the environment whitelist is longer than the cap",
            Self::InvalidEnvironmentName => {
                "an environment name is not a plain ASCII identifier within its cap"
            }
            Self::TooManyAllowedDirectories => "the spec declares more directories than the cap",
            Self::TooManyAllowedHosts => "the spec declares more hosts than the cap",
            Self::InvalidHost => "a host name is not a lower-case dotted DNS name",
            Self::TimeoutOutOfRange => "a timeout is outside the min/max range",
            Self::FrameLimitOutOfRange => "the frame cap is outside the min/max range",
        }
    }
}

impl fmt::Display for SpecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::error::Error for SpecError {}

/// Everything the launcher needs to start one MCP server, plus the limits it must respect.
///
/// Built with setters, validated once with [`ServerSpec::validate`]. The fields are private so a
/// value that skipped validation cannot be read as one that did not: [`ServerSpec::new`] only
/// fills in defaults, and the launcher re-validates anyway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSpec {
    executable: PathBuf,
    arguments: Vec<String>,
    environment_whitelist: Vec<String>,
    working_directory: PathBuf,
    allowed_directories: Vec<PathBuf>,
    allowed_hosts: Vec<String>,
    start_timeout: Duration,
    call_timeout: Duration,
    idle_timeout: Duration,
    max_frame_bytes: usize,
}

impl ServerSpec {
    /// A spec that runs `executable` with `working_directory` as both its working directory and
    /// its only declared directory.
    ///
    /// Everything else is a default: no arguments, an empty environment whitelist, no host
    /// names, the three default timeouts and the default frame cap.
    pub fn new(executable: impl Into<PathBuf>, working_directory: impl Into<PathBuf>) -> Self {
        let working_directory = working_directory.into();
        Self {
            executable: executable.into(),
            arguments: Vec::new(),
            environment_whitelist: Vec::new(),
            allowed_directories: vec![working_directory.clone()],
            working_directory,
            allowed_hosts: Vec::new(),
            start_timeout: DEFAULT_START_TIMEOUT,
            call_timeout: DEFAULT_CALL_TIMEOUT,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            max_frame_bytes: DEFAULT_MAX_FRAME_BYTES,
        }
    }

    /// Replaces the argument vector. Arguments are passed verbatim; there is no shell.
    pub fn with_arguments(mut self, arguments: impl IntoIterator<Item = String>) -> Self {
        self.arguments = arguments.into_iter().collect();
        self
    }

    /// Replaces the environment whitelist.
    ///
    /// These are *names*. The child inherits a variable only when its name appears here **and**
    /// the variable exists in the launching process; every other variable is cleared.
    pub fn with_environment_whitelist(mut self, names: impl IntoIterator<Item = String>) -> Self {
        self.environment_whitelist = names.into_iter().collect();
        self
    }

    /// Replaces the whole set of declared directories.
    ///
    /// The working directory must be inside one of them, so a replacement that drops it makes
    /// [`ServerSpec::validate`] fail with
    /// [`SpecError::WorkingDirectoryOutsideAllowedDirectories`].
    pub fn with_allowed_directories(
        mut self,
        directories: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        self.allowed_directories = directories.into_iter().collect();
        self
    }

    /// Replaces the declared host names, lower-casing and de-duplicating them.
    ///
    /// Normalising here (rather than in `validate`) is what lets the capability layer compare a
    /// spec's host list against a [`CapabilitySet`](https://docs.rs) without re-implementing the
    /// same case folding.
    pub fn with_allowed_hosts(mut self, hosts: impl IntoIterator<Item = String>) -> Self {
        let mut hosts: Vec<String> = hosts.into_iter().map(|host| host.to_lowercase()).collect();
        hosts.sort();
        hosts.dedup();
        self.allowed_hosts = hosts;
        self
    }

    /// Sets the startup budget (the `initialize` handshake).
    pub fn with_start_timeout(mut self, timeout: Duration) -> Self {
        self.start_timeout = timeout;
        self
    }

    /// Sets the per-call budget.
    pub fn with_call_timeout(mut self, timeout: Duration) -> Self {
        self.call_timeout = timeout;
        self
    }

    /// Sets the idle budget.
    pub fn with_idle_timeout(mut self, timeout: Duration) -> Self {
        self.idle_timeout = timeout;
        self
    }

    /// Sets the largest single frame (one JSON-RPC message on one line) the client will accept.
    pub fn with_max_frame_bytes(mut self, max_frame_bytes: usize) -> Self {
        self.max_frame_bytes = max_frame_bytes;
        self
    }

    /// The executable to start.
    pub fn executable(&self) -> &Path {
        &self.executable
    }

    /// The argument vector, verbatim.
    pub fn arguments(&self) -> &[String] {
        &self.arguments
    }

    /// The environment variable names the child may inherit.
    pub fn environment_whitelist(&self) -> &[String] {
        &self.environment_whitelist
    }

    /// The working directory the child is given. Never inherited from the caller.
    pub fn working_directory(&self) -> &Path {
        &self.working_directory
    }

    /// The directories the server declares it needs.
    pub fn allowed_directories(&self) -> &[PathBuf] {
        &self.allowed_directories
    }

    /// The host names the server declares it needs.
    pub fn allowed_hosts(&self) -> &[String] {
        &self.allowed_hosts
    }

    /// The `initialize` budget.
    pub fn start_timeout(&self) -> Duration {
        self.start_timeout
    }

    /// The per-call budget.
    pub fn call_timeout(&self) -> Duration {
        self.call_timeout
    }

    /// The idle budget.
    pub fn idle_timeout(&self) -> Duration {
        self.idle_timeout
    }

    /// The largest accepted frame, in bytes.
    pub fn max_frame_bytes(&self) -> usize {
        self.max_frame_bytes
    }

    /// Checks every bound, purely.
    ///
    /// The check order is fixed and documented so a spec with two problems always reports the
    /// same one: executable shape, then paths, then the directory/working-directory relation,
    /// then arguments, then the environment whitelist, then allowed directories, then hosts, then
    /// the timeouts and the frame cap.
    ///
    /// # Errors
    ///
    /// The first [`SpecError`] that applies.
    pub fn validate(&self) -> Result<(), SpecError> {
        self.validate_executable()?;
        self.validate_path_shape(&self.working_directory)?;
        for directory in &self.allowed_directories {
            self.validate_path_shape(directory)?;
        }

        if self.allowed_directories.len() > MAX_ALLOWED_DIRECTORIES {
            return Err(SpecError::TooManyAllowedDirectories);
        }
        if !self
            .allowed_directories
            .iter()
            .any(|directory| path_is_within(&self.executable, directory))
        {
            return Err(SpecError::ExecutableOutsideAllowedDirectories);
        }
        if !self
            .allowed_directories
            .iter()
            .any(|directory| path_is_within(&self.working_directory, directory))
        {
            return Err(SpecError::WorkingDirectoryOutsideAllowedDirectories);
        }

        if self.arguments.len() > MAX_ARGUMENTS {
            return Err(SpecError::TooManyArguments);
        }
        for argument in &self.arguments {
            if argument.len() > MAX_ARGUMENT_BYTES {
                return Err(SpecError::ArgumentTooLong);
            }
            if argument.contains('\0') {
                return Err(SpecError::ArgumentContainsNul);
            }
        }

        if self.environment_whitelist.len() > MAX_ENVIRONMENT_NAMES {
            return Err(SpecError::TooManyEnvironmentNames);
        }
        for name in &self.environment_whitelist {
            if !is_valid_environment_name(name) {
                return Err(SpecError::InvalidEnvironmentName);
            }
        }

        if self.allowed_hosts.len() > MAX_ALLOWED_HOSTS {
            return Err(SpecError::TooManyAllowedHosts);
        }
        for host in &self.allowed_hosts {
            if !is_valid_host(host) {
                return Err(SpecError::InvalidHost);
            }
        }

        for timeout in [self.start_timeout, self.call_timeout, self.idle_timeout] {
            if timeout < MIN_TIMEOUT || timeout > MAX_TIMEOUT {
                return Err(SpecError::TimeoutOutOfRange);
            }
        }
        if !(MIN_FRAME_BYTES_LIMIT..=MAX_FRAME_BYTES_LIMIT).contains(&self.max_frame_bytes) {
            return Err(SpecError::FrameLimitOutOfRange);
        }
        Ok(())
    }

    /// Validates [`ServerSpec::executable`] on its own.
    fn validate_executable(&self) -> Result<(), SpecError> {
        if self.executable.as_os_str().is_empty() {
            return Err(SpecError::EmptyExecutable);
        }
        if path_bytes(&self.executable) > MAX_EXECUTABLE_BYTES {
            return Err(SpecError::PathTooLong);
        }
        self.validate_path_shape(&self.executable)
    }

    /// Validates one path's absolute/shape rules.
    fn validate_path_shape(&self, path: &Path) -> Result<(), SpecError> {
        if path_bytes(path) > MAX_EXECUTABLE_BYTES {
            return Err(SpecError::PathTooLong);
        }
        if path.as_os_str().to_string_lossy().contains('\0') {
            return Err(SpecError::PathContainsNul);
        }
        if !path.is_absolute() {
            return Err(SpecError::PathNotAbsolute);
        }
        Ok(())
    }
}

/// The byte length of a path, lossily: non-UTF-8 paths are still bounded.
fn path_bytes(path: &Path) -> usize {
    path.as_os_str().to_string_lossy().len()
}

/// Whether `child` is `parent` or inside it, lexically.
///
/// Deliberately lexical: canonicalising would need the filesystem, which would make validation
/// impure and would make a spec depend on what happens to exist when it is checked. `..`
/// components are rejected by [`ServerSpec::validate`] only indirectly (they are kept as
/// components), so this function treats them as ordinary names — a spec that says
/// `/allowed/../etc` declares `/allowed/../etc`, and the launcher sets exactly that as the
/// working directory.
fn path_is_within(child: &Path, parent: &Path) -> bool {
    let mut child = child.components();
    for expected in parent.components() {
        match child.next() {
            Some(Component::Prefix(left)) => {
                let Component::Prefix(right) = expected else {
                    return false;
                };
                if !os_str_eq(left.as_os_str(), right.as_os_str()) {
                    return false;
                }
            }
            Some(Component::RootDir) => {
                if !matches!(expected, Component::RootDir) {
                    return false;
                }
            }
            Some(Component::CurDir) => {
                if !matches!(expected, Component::CurDir) {
                    return false;
                }
            }
            Some(Component::ParentDir) => {
                if !matches!(expected, Component::ParentDir) {
                    return false;
                }
            }
            Some(Component::Normal(left)) => {
                let Component::Normal(right) = expected else {
                    return false;
                };
                if !os_str_eq(left, right) {
                    return false;
                }
            }
            None => return false,
        }
    }
    true
}

/// Compares two OS strings, ignoring ASCII case on Windows.
fn os_str_eq(left: &std::ffi::OsStr, right: &std::ffi::OsStr) -> bool {
    if cfg!(windows) {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    } else {
        left == right
    }
}

/// Whether `name` is a plain ASCII identifier an environment variable may carry.
fn is_valid_environment_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ENVIRONMENT_NAME_BYTES
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !name.as_bytes()[0].is_ascii_digit()
}

/// Whether `host` is a lower-case dotted DNS name this client will accept in a declaration.
///
/// Shape only: no wildcard, no port, no scheme, no upper case, no trailing dot. A dotted quad is
/// accepted as four numeric labels, which is what it lexically is; whether the server may *reach*
/// it is a policy question for `agent-runtime`, not a parsing question for this crate.
fn is_valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > MAX_HOST_BYTES {
        return false;
    }
    if host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    })
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_FRAME_BYTES_LIMIT, MIN_FRAME_BYTES_LIMIT, MIN_TIMEOUT, PROTOCOL_VERSION, ServerSpec,
        SpecError, is_valid_environment_name, is_valid_host, path_is_within,
    };
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    fn absolute(name: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:\\mcp\\{name}"))
        } else {
            PathBuf::from(format!("/mcp/{name}"))
        }
    }

    fn base() -> ServerSpec {
        ServerSpec::new(absolute("work").join("server.exe"), absolute("work"))
    }

    #[test]
    fn the_spec_codes_are_stable() {
        let expected = [
            "empty_executable",
            "path_not_absolute",
            "path_too_long",
            "path_contains_nul",
            "executable_outside_allowed_directories",
            "working_directory_outside_allowed_directories",
            "too_many_arguments",
            "argument_too_long",
            "argument_contains_nul",
            "too_many_environment_names",
            "invalid_environment_name",
            "too_many_allowed_directories",
            "too_many_allowed_hosts",
            "invalid_host",
            "timeout_out_of_range",
            "frame_limit_out_of_range",
        ];
        assert_eq!(SpecError::ALL.len(), expected.len());
        for (code, spelling) in SpecError::ALL.iter().zip(expected.iter()) {
            assert_eq!(code.as_str(), *spelling);
            assert_eq!(code.to_string(), *spelling);
            assert!(!code.describe().is_empty());
        }
        let unique: BTreeSet<&str> = SpecError::ALL.iter().map(|code| code.as_str()).collect();
        assert_eq!(unique.len(), SpecError::ALL.len());
    }

    #[test]
    fn the_default_spec_is_valid() {
        assert_eq!(base().validate(), Ok(()));
    }

    #[test]
    fn a_relative_path_is_refused() {
        let spec = ServerSpec::new(PathBuf::from("server.exe"), absolute("work"));
        assert_eq!(spec.validate(), Err(SpecError::PathNotAbsolute));
    }

    #[test]
    fn an_empty_executable_is_refused_before_anything_else() {
        let spec = ServerSpec::new(PathBuf::new(), absolute("work"));
        assert_eq!(spec.validate(), Err(SpecError::EmptyExecutable));
    }

    #[test]
    fn an_executable_outside_every_declared_directory_is_refused() {
        let spec = base().with_allowed_directories([absolute("elsewhere")]);
        assert_eq!(
            spec.validate(),
            Err(SpecError::ExecutableOutsideAllowedDirectories)
        );
    }

    #[test]
    fn a_working_directory_outside_every_declared_directory_is_refused() {
        let spec = ServerSpec::new(absolute("elsewhere").join("server.exe"), absolute("work"))
            .with_allowed_directories([absolute("elsewhere")]);
        assert_eq!(
            spec.validate(),
            Err(SpecError::WorkingDirectoryOutsideAllowedDirectories)
        );
    }

    #[test]
    fn the_working_directory_is_inside_the_default_allowed_set() {
        let spec = base();
        assert_eq!(spec.allowed_directories(), [absolute("work")]);
        assert_eq!(spec.working_directory(), absolute("work"));
    }

    #[test]
    fn arguments_are_bounded_and_free_of_nul() {
        let too_many: Vec<String> = (0..33).map(|index| index.to_string()).collect();
        assert_eq!(
            base().with_arguments(too_many).validate(),
            Err(SpecError::TooManyArguments)
        );
        assert_eq!(
            base().with_arguments(["x".repeat(513)]).validate(),
            Err(SpecError::ArgumentTooLong)
        );
        assert_eq!(
            base().with_arguments(["a\0b".to_owned()]).validate(),
            Err(SpecError::ArgumentContainsNul)
        );
        assert_eq!(base().with_arguments(["ok".to_owned()]).validate(), Ok(()));
    }

    #[test]
    fn environment_names_are_identifiers() {
        assert!(is_valid_environment_name("PATH"));
        assert!(is_valid_environment_name("_x1"));
        assert!(!is_valid_environment_name(""));
        assert!(!is_valid_environment_name("1PATH"));
        assert!(!is_valid_environment_name("PA TH"));
        assert!(!is_valid_environment_name("PATH=VALUE"));
        assert!(!is_valid_environment_name("PÄTH"));
        assert!(!is_valid_environment_name(&"A".repeat(65)));
        let spec = base().with_environment_whitelist(["ok".to_owned(), "not ok".to_owned()]);
        assert_eq!(spec.validate(), Err(SpecError::InvalidEnvironmentName));
    }

    #[test]
    fn environment_names_are_capped() {
        let names: Vec<String> = (0..17).map(|index| format!("VAR_{index}")).collect();
        assert_eq!(
            base().with_environment_whitelist(names).validate(),
            Err(SpecError::TooManyEnvironmentNames)
        );
    }

    #[test]
    fn hosts_are_lower_case_dotted_names() {
        assert!(is_valid_host("api.example.com"));
        assert!(is_valid_host("127.0.0.1"));
        assert!(is_valid_host("a"));
        assert!(!is_valid_host(""));
        assert!(!is_valid_host("API.example.com"));
        assert!(!is_valid_host("api.example.com."));
        assert!(!is_valid_host(".api.example.com"));
        assert!(!is_valid_host("api..example.com"));
        assert!(!is_valid_host("-api.example.com"));
        assert!(!is_valid_host("api.example.com:443"));
        assert!(!is_valid_host("https://api.example.com"));
        assert!(!is_valid_host(&format!("{}.com", "a".repeat(64))));
    }

    #[test]
    fn allowed_hosts_are_normalised_and_deduplicated() {
        let spec = base().with_allowed_hosts([
            "API.example.com".to_owned(),
            "api.example.com".to_owned(),
            "b.example.com".to_owned(),
        ]);
        assert_eq!(
            spec.allowed_hosts(),
            ["api.example.com".to_owned(), "b.example.com".to_owned()]
        );
        assert_eq!(spec.validate(), Ok(()));
    }

    #[test]
    fn allowed_hosts_are_capped() {
        let hosts: Vec<String> = (0..9)
            .map(|index| format!("h{index}.example.com"))
            .collect();
        assert_eq!(
            base().with_allowed_hosts(hosts).validate(),
            Err(SpecError::TooManyAllowedHosts)
        );
    }

    #[test]
    fn timeouts_and_the_frame_cap_are_bounded() {
        assert_eq!(
            base().with_call_timeout(Duration::ZERO).validate(),
            Err(SpecError::TimeoutOutOfRange)
        );
        assert_eq!(
            base()
                .with_idle_timeout(Duration::from_secs(601))
                .validate(),
            Err(SpecError::TimeoutOutOfRange)
        );
        assert_eq!(base().with_start_timeout(MIN_TIMEOUT).validate(), Ok(()));
        assert_eq!(
            base()
                .with_max_frame_bytes(MIN_FRAME_BYTES_LIMIT - 1)
                .validate(),
            Err(SpecError::FrameLimitOutOfRange)
        );
        assert_eq!(
            base()
                .with_max_frame_bytes(MAX_FRAME_BYTES_LIMIT + 1)
                .validate(),
            Err(SpecError::FrameLimitOutOfRange)
        );
        assert_eq!(
            base()
                .with_max_frame_bytes(MIN_FRAME_BYTES_LIMIT)
                .validate(),
            Ok(())
        );
    }

    #[test]
    fn every_path_is_capped_and_nul_free() {
        let long = format!("C:\\{}", "a".repeat(1024));
        assert_eq!(
            ServerSpec::new(PathBuf::from(&long), absolute("work")).validate(),
            Err(SpecError::PathTooLong)
        );
        assert_eq!(
            base()
                .with_allowed_directories([PathBuf::from("C:\\a\0b")])
                .validate(),
            Err(SpecError::PathContainsNul)
        );
    }

    #[test]
    fn too_many_directories_is_refused() {
        let directories: Vec<PathBuf> = (0..9)
            .map(|index| absolute(&format!("dir{index}")))
            .collect();
        assert_eq!(
            base().with_allowed_directories(directories).validate(),
            Err(SpecError::TooManyAllowedDirectories)
        );
    }

    #[test]
    fn containment_is_lexical_and_component_wise() {
        assert!(path_is_within(&absolute("work"), &absolute("work")));
        assert!(path_is_within(&absolute("work/child"), &absolute("work")));
        assert!(!path_is_within(&absolute("workshop"), &absolute("work")));
        assert!(!path_is_within(&absolute("work"), &absolute("work/child")));
        assert!(!path_is_within(Path::new("/etc/passwd"), &absolute("work")));
    }

    #[test]
    fn the_protocol_version_is_a_dated_revision() {
        assert_eq!(PROTOCOL_VERSION, "2025-06-18");
        assert!(
            PROTOCOL_VERSION.len() == 10 && PROTOCOL_VERSION.as_bytes()[4] == b'-',
            "a protocol revision is YYYY-MM-DD"
        );
    }
}
